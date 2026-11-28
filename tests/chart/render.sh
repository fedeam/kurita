#!/usr/bin/env bash
# Chart check: lints and renders charts/kurita in both RBAC scopes, with one and two replicas, with
# the NetworkPolicy on and off, and with and without extra GitOps markers, and checks the rendered
# objects against docs/reference/helm-chart.md: the exact set of objects, the exact rules of each
# scope and of the Lease (a rule more or a verb more fails), that both scopes grant the same rules,
# the "Never" list of docs/adr/0006-security-model-and-action-catalog.md point 11 and
# docs/adr/0008-contract-with-kausa.md point 7, the bindings, the container's exact arguments and
# environment, the Pod's security settings, the PodDisruptionBudget, the spread and the
# NetworkPolicy, the CustomResourceDefinition (its schema equal to
# charts/kurita/files/remediation-schema.json, its status subresource declared, no rule on it),
# the reader ClusterRole, that nothing renders a Secret, a ConfigMap or a webhook, that the output
# is ASCII, NOTES.txt, the chart's metadata, every refusal of kurita.validate with its exact
# message, and that hostile values are refused or rendered inert. It keeps the container's
# arguments of every render in tests/chart/args.json, which tests/chart.rs parses with kurita's
# parser; KURITA_UPDATE_GOLDEN=1 rewrites that file.
# Needs helm, jq, awk, sed and coreutils (shellcheck when installed), and never contacts a cluster
# (KUBECONFIG points nowhere) or the network.
# Run it from anywhere: tests/chart/render.sh. It prints one line per check and exits 1 if any
# failed. HELM names the binary.
# No pipefail: grep -q ends a pipe early, and its writer's SIGPIPE is not a failure.
set -eu

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
CHART="$ROOT/charts/kurita"
SCHEMA="$CHART/files/remediation-schema.json"
HELM=${HELM:-helm}
KUBE_VERSION=1.36.0
RELEASE=kurita
NAMESPACE=kurita-system
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
export KUBECONFIG=/nonexistent/kurita-chart-tests/kubeconfig
FAILURES=0

fail() {
  echo "FAIL: $*" >&2
  FAILURES=$((FAILURES + 1))
}
ok() { echo "ok: $*"; }
# passed SINCE NAME: prints ok when no check failed since FAILURES was SINCE.
passed() { if [ "$FAILURES" = "$1" ]; then ok "$2"; fi; }

# render OUT ARGS...: helm template of the chart into OUT, its stderr into OUT.err. RELEASE_NAME
# and CHART_DIR override the release and the chart.
render() {
  local out=$1
  shift
  "$HELM" template "${RELEASE_NAME:-$RELEASE}" "${CHART_DIR:-$CHART}" \
    --kube-version "$KUBE_VERSION" --namespace "$NAMESPACE" "$@" >"$out" 2>"$out.err"
}

# A chart that turns YAML documents into JSON with Helm alone: each document of input.yaml, read
# with fromYaml, is written as one JSON line. A document that is not valid YAML gives an object
# with an Error key, which to_json refuses.
YAML_DOCS="$WORK/yaml-docs"
mkdir -p "$YAML_DOCS/templates"
printf '%s\n' 'apiVersion: v2' 'name: yaml-docs' 'version: 0.0.0' >"$YAML_DOCS/Chart.yaml"
cat >"$YAML_DOCS/templates/docs.yaml" <<'TEMPLATE'
{{- range $doc := regexSplit "(?m)^---[ \t]*$" (.Files.Get "input.yaml") -1 }}
{{- $o := fromYaml $doc }}
{{- if $o }}
# doc {{ $o | toJson }}
{{- end }}
{{- end }}
TEMPLATE

# to_json IN OUT: the documents of IN as one JSON array in OUT.
to_json() {
  cp "$1" "$YAML_DOCS/input.yaml"
  "$HELM" template yaml-docs "$YAML_DOCS" >"$2.raw" 2>"$2.err" || return 1
  sed -n 's/^# doc //p' "$2.raw" | jq -s . >"$2" || return 1
  [ "$(jq '[.[] | select(has("Error"))] | length' "$2")" = 0 ] || return 1
}

# same NAME ACTUAL EXPECTED: fails NAME unless the two JSON texts are equal, keys sorted.
same() {
  local a e
  a=$(printf '%s' "$2" | jq -S -c .) || { fail "$1: not JSON: $2"; return 0; }
  e=$(printf '%s' "$3" | jq -S -c .)
  [ "$a" = "$e" ] || fail "$1: got $a, expected $e"
}

# q FILE FILTER: the compact JSON of FILTER over the documents of FILE.
q() { jq -c "$2" "$1"; }

# The rules of 0006 point 11 and 0008 point 7, in the order of kurita.rules.
RULES='[
  {"apiGroups": [""], "resources": ["pods"], "verbs": ["get"]},
  {"apiGroups": ["apps"], "resources": ["deployments"], "verbs": ["get"]},
  {"apiGroups": ["apps"], "resources": ["replicasets"], "verbs": ["get", "list"]},
  {"apiGroups": ["batch"], "resources": ["jobs"], "verbs": ["get"]},
  {"apiGroups": [""], "resources": ["persistentvolumeclaims"], "verbs": ["get"]},
  {"apiGroups": ["autoscaling"], "resources": ["horizontalpodautoscalers"], "verbs": ["get"]},
  {"apiGroups": [""], "resources": ["events"], "verbs": ["create"]},
  {"apiGroups": ["kausa.fedeam.com"], "resources": ["incidents"], "verbs": ["list", "watch"]},
  {"apiGroups": ["kurita.fedeam.com"], "resources": ["remediations"],
   "verbs": ["create", "list", "delete"]}
]'
# lease_rules FULLNAME: the one rule of the Lease's Role.
lease_rules() {
  printf '[{"apiGroups": ["coordination.k8s.io"], "resources": ["leases"],
    "resourceNames": ["%s-leader"], "verbs": ["get", "patch"]}]' "$1"
}
READER_RULES='[{"apiGroups": ["kurita.fedeam.com"], "resources": ["remediations"],
  "verbs": ["get", "list", "watch"]}]'

# The "Never" list, over every rule bound to kurita's ServiceAccount (stdin: the documents). Each
# output line is a broken rule.
NEVER=$(
  cat <<'JQ'
  def workloads: ["pods", "deployments", "replicasets", "jobs", "statefulsets", "daemonsets",
    "cronjobs", "replicationcontrollers", "persistentvolumeclaims", "horizontalpodautoscalers"];
  def writes: ["create", "update", "patch", "delete", "deletecollection"];
  .[] | select(.kind == "ClusterRole" or .kind == "Role")
  | select(.metadata.name | endswith("-remediation-reader") | not)
  | .metadata.name as $role | .rules[] | . as $r
  | (if ($r.apiGroups + $r.resources + $r.verbs) | any(. == "*") then "a wildcard" else empty end),
    ($r.resources[] | select(test("/")) | "the subresource \(.)"),
    ($r.resources[] | select(. == "secrets" or . == "configmaps" or . == "nodes")
      | "the resource \(.)"),
    (if ($r.resources | index("events")) and ($r.verbs | any(. == "get" or . == "list" or
      . == "watch")) then "a read of Events" else empty end),
    (if ($r.resources | any(. as $x | workloads | index($x))) and ($r.verbs | index("watch"))
      then "watch on a workload" else empty end),
    (if ($r.resources | index("pods")) and ($r.verbs | any(. == "list" or . == "watch"))
      then "list or watch on pods" else empty end),
    (if ($r.resources | any(. as $x | workloads | index($x))) and
      ($r.verbs | any(. as $v | writes | index($v))) then "a write on a workload" else empty end),
    (if ($r.resources | index("incidents")) and ($r.verbs | any(. != "list" and . != "watch"))
      then "a verb on incidents other than list and watch" else empty end),
    (if ($r.resources | index("remediations")) and ($r.verbs | any(. == "update" or
      . == "patch" or . == "deletecollection" or . == "get" or . == "watch"))
      then "a verb on remediations other than create, list and delete" else empty end),
    (if ($r.resources | index("leases")) and (($r.resourceNames // []) | length) != 1
      then "a Lease rule without exactly one resourceNames" else empty end),
    (if ($r.resources | index("leases")) and ($r.verbs | any(. != "get" and . != "patch"))
      then "a verb on the Lease other than get and patch" else empty end)
  | "\($role): \(.)"
JQ
)

# expected_objects SCOPE REPLICAS NP FULLNAME NAMESPACE...: Kind|namespace|name of every object,
# sorted.
expected_objects() {
  local scope=$1 replicas=$2 np=$3 full=$4 ns
  shift 4
  {
    echo "ServiceAccount|$NAMESPACE|${SA_NAME:-$full}"
    echo "Lease|$NAMESPACE|$full-leader"
    echo "Role|$NAMESPACE|$full-leader"
    echo "RoleBinding|$NAMESPACE|$full-leader"
    echo "CustomResourceDefinition||remediations.kurita.fedeam.com"
    echo "ClusterRole||$full-remediation-reader"
    echo "Deployment|$NAMESPACE|$full"
    echo "Service|$NAMESPACE|$full-metrics"
    if [ "$scope" = cluster ]; then
      echo "ClusterRole||$full"
      echo "ClusterRoleBinding||$full"
    else
      for ns in "$@"; do
        echo "Role|$ns|$full"
        echo "RoleBinding|$ns|$full"
      done
    fi
    if [ "$replicas" = 2 ]; then echo "PodDisruptionBudget|$NAMESPACE|$full"; fi
    if [ "$np" = on ]; then echo "NetworkPolicy|$NAMESPACE|$full"; fi
  } | sort
}

CIDRS='{192.0.2.1/32,2001:db8::1/128}'
NP_ON=(--set networkPolicy.enabled=true --set "networkPolicy.apiServer.cidrs=$CIDRS")
SELECTOR='{"app.kubernetes.io/name": "kurita", "app.kubernetes.io/instance": "kurita"}'

# check_objects NAME JSON SCOPE REPLICAS NP FULLNAME NAMESPACE...: the exact set of objects, and no
# Secret, ConfigMap or webhook among them.
check_objects() {
  local name=$1 json=$2
  shift 2
  jq -r '.[] | "\(.kind)|\(.metadata.namespace // "")|\(.metadata.name)"' "$json" | sort \
    >"$json.objects"
  expected_objects "$@" >"$json.objects-expected"
  diff -u "$json.objects-expected" "$json.objects" >"$json.objects-diff" ||
    fail "$name: the objects are not the expected ones: $(cat "$json.objects-diff")"
}

# check_text NAME FILE: nothing in the raw render names a Secret, a ConfigMap or a webhook, and the
# text is ASCII.
check_text() {
  local name=$1 file=$2
  local kinds='Secret|ConfigMap|MutatingWebhookConfiguration|ValidatingWebhookConfiguration'
  kinds="$kinds|ValidatingAdmissionPolicy|ValidatingAdmissionPolicyBinding|MutatingAdmissionPolicy"
  kinds="$kinds|APIService"
  if grep -Eq "^kind: *($kinds)\$" "$file"; then
    fail "$name: renders a Secret, a ConfigMap, a webhook or an APIService"
  fi
  if grep -Eiq 'secretKeyRef|configMapKeyRef|secretName|configMap:|envFrom|webhook' "$file"; then
    fail "$name: refers to a Secret, a ConfigMap or a webhook"
  fi
  [ "$(LC_ALL=C tr -d '\011\012\040-\176' <"$file" | wc -c | tr -d ' ')" = 0 ] ||
    fail "$name: the render is not printable ASCII"
}

# check_render NAME SCOPE REPLICAS NP MARKERS NAMESPACES: one render of the matrix, MARKERS and
# NAMESPACES comma-separated (empty for none), and every check of its objects.
check_render() {
  local name=$1 scope=$2 replicas=$3 np=$4 markers=$5 list=$6
  local out="$WORK/render-$name" since=$FAILURES ns
  local values=(--set "rbac.scope=$scope")
  local namespaces=() marker_list=()
  IFS=, read -r -a namespaces <<<"$list"
  IFS=, read -r -a marker_list <<<"$markers"
  if [ "$scope" = namespaced ]; then values+=(--set "rbac.namespaces={$list}"); fi
  if [ "$replicas" = 2 ]; then values+=(--set replicaCount=2); fi
  if [ "$np" = on ]; then values+=("${NP_ON[@]}"); fi
  if [ -n "$markers" ]; then values+=(--set "gitops.extraMarkers={$markers}"); fi
  if ! render "$out" "${values[@]}"; then
    fail "$name does not render: $(cat "$out.err")"
    return 0
  fi
  if ! to_json "$out" "$out.json"; then
    fail "$name: the render is not valid YAML: $(cat "$out.json.err" 2>/dev/null)"
    return 0
  fi
  local json="$out.json"
  check_objects "$name" "$json" "$scope" "$replicas" "$np" kurita \
    ${namespaces[@]+"${namespaces[@]}"}
  check_text "$name" "$out"

  # The rules: every Role or ClusterRole named kurita has exactly RULES, and the one rule of the
  # Lease's Role; the "Never" list holds.
  local roles
  roles=$(q "$json" '[.[] | select((.kind == "Role" or .kind == "ClusterRole") and
    .metadata.name == "kurita")]')
  if [ "$scope" = cluster ]; then
    [ "$(printf '%s' "$roles" | jq '[.[] | select(.kind == "ClusterRole")] | length')" = 1 ] ||
      fail "$name: not exactly one ClusterRole named kurita"
  fi
  [ "$(printf '%s' "$roles" | jq 'length')" -ge 1 ] || fail "$name: no Role or ClusterRole kurita"
  # A loop that reads a pipe would run in a subshell, where fail does not count.
  while IFS= read -r rules; do
    same "$name: the rules" "$rules" "$RULES"
  done < <(printf '%s' "$roles" | jq -c '.[].rules')
  printf '%s' "$roles" | jq -c '.[0].rules' >"$WORK/rules-$name"
  same "$name: the Lease's rule" \
    "$(q "$json" '.[] | select(.kind == "Role" and .metadata.name == "kurita-leader") | .rules')" \
    "$(lease_rules kurita)"
  jq -r "$NEVER" "$json" >"$out.never"
  [ ! -s "$out.never" ] || fail "$name: breaks the Never list: $(cat "$out.never")"
  [ "$(q "$json" '[.[] | select(.kind == "Role" or .kind == "ClusterRole") | .rules[] |
      (.apiGroups + .resources + .verbs + (.resourceNames // []))[] | select(test("[*/]"))]
      | length')" = 0 ] || fail "$name: a rule names a wildcard or a subresource"

  # Aggregation: no role the chart renders aggregates others into itself, and only the reader is
  # aggregated into a built-in role (to view, below). Each role is rules and metadata only.
  [ "$(q "$json" '[.[] | select((.kind == "Role" or .kind == "ClusterRole") and
      has("aggregationRule"))] | length')" = 0 ] || fail "$name: a role has an aggregationRule"
  same "$name: the roles' fields" "$(q "$json" '[.[] | select(.kind == "Role" or
      .kind == "ClusterRole") | keys] | unique')" '[["apiVersion", "kind", "metadata", "rules"]]'
  same "$name: the aggregation labels of every role but the reader" \
    "$(q "$json" '[.[] | select((.kind == "Role" or .kind == "ClusterRole") and
      .metadata.name != "kurita-remediation-reader") | .metadata.labels | keys[]
      | select(startswith("rbac.authorization.k8s.io/"))]')" '[]'

  # The ServiceAccount: its name and labels, and no other field (no secrets, no automount).
  same "$name: the ServiceAccount's fields" \
    "$(q "$json" '[.[] | select(.kind == "ServiceAccount") | {keys: keys,
      metadata: (.metadata | keys)}]')" \
    '[{"keys": ["apiVersion", "kind", "metadata"], "metadata": ["labels", "name", "namespace"]}]'

  # The bindings: every one binds kurita's ServiceAccount, and nothing else, to the chart's roles.
  same "$name: the bindings' subjects" \
    "$(q "$json" '[.[] | select(.kind == "RoleBinding" or .kind == "ClusterRoleBinding")
      | .subjects] | unique')" \
    "[[{\"kind\": \"ServiceAccount\", \"name\": \"kurita\", \"namespace\": \"$NAMESPACE\"}]]"
  same "$name: the bindings' roles" \
    "$(q "$json" '[.[] | select(.kind == "RoleBinding" or .kind == "ClusterRoleBinding")
      | "\(.kind)|\(.metadata.namespace // "")|\(.metadata.name)|\(.roleRef.apiGroup)|"
        + "\(.roleRef.kind)|\(.roleRef.name)"]
      | sort')" \
    "$(
      {
        echo "RoleBinding|$NAMESPACE|kurita-leader|rbac.authorization.k8s.io|Role|kurita-leader"
        if [ "$scope" = cluster ]; then
          echo "ClusterRoleBinding||kurita|rbac.authorization.k8s.io|ClusterRole|kurita"
        else
          for ns in "${namespaces[@]}"; do
            echo "RoleBinding|$ns|kurita|rbac.authorization.k8s.io|Role|kurita"
          done
        fi
      } | jq -R . | jq -s 'sort'
    )"

  # The Lease: empty spec, in the release namespace.
  same "$name: the Lease" \
    "$(q "$json" '[.[] | select(.kind == "Lease")
      | {apiVersion, ns: .metadata.namespace, spec}]')" \
    "[{\"apiVersion\": \"coordination.k8s.io/v1\", \"ns\": \"$NAMESPACE\", \"spec\": {}}]"

  # The Deployment.
  local expected_args=(run --leader-lease "$NAMESPACE/kurita-leader")
  for ns in ${namespaces[@]+"${namespaces[@]}"}; do expected_args+=(--namespace "$ns"); done
  expected_args+=(--remediation-days 7)
  for m in ${marker_list[@]+"${marker_list[@]}"}; do expected_args+=(--gitops-marker "$m"); done
  expected_args+=(--metrics-address '[::]:9090')
  local deploy pod container
  deploy=$(q "$json" '[.[] | select(.kind == "Deployment")][0]')
  pod=$(printf '%s' "$deploy" | jq -c '.spec.template.spec')
  container=$(printf '%s' "$pod" | jq -c '.containers[0]')
  same "$name: the container's arguments" "$(printf '%s' "$container" | jq -c '.args')" \
    "$(printf '%s\n' "${expected_args[@]}" | jq -R . | jq -s -c .)"
  same "$name: the container's environment" "$(printf '%s' "$container" | jq -c '.env')" \
    '[{"name": "POD_NAME", "valueFrom": {"fieldRef": {"fieldPath": "metadata.name"}}}]'
  same "$name: the container's fields" "$(printf '%s' "$container" | jq -c 'keys')" \
    '["args", "env", "image", "imagePullPolicy", "livenessProbe", "name", "ports",
      "readinessProbe", "resources", "securityContext"]'
  same "$name: the container" "$(printf '%s' "$container" | jq -c '{name, image, imagePullPolicy,
      ports, livenessProbe, readinessProbe, securityContext, resources}')" \
    '{"name": "kurita", "image": "ghcr.io/fedeam/kurita:0.1.0-dev",
      "imagePullPolicy": "IfNotPresent",
      "ports": [{"name": "metrics", "containerPort": 9090, "protocol": "TCP"}],
      "livenessProbe": {"httpGet": {"path": "/healthz", "port": "metrics"}, "periodSeconds": 20,
        "timeoutSeconds": 3},
      "readinessProbe": {"httpGet": {"path": "/readyz", "port": "metrics"}, "periodSeconds": 10,
        "timeoutSeconds": 3},
      "securityContext": {"allowPrivilegeEscalation": false, "readOnlyRootFilesystem": true,
        "capabilities": {"drop": ["ALL"]}},
      "resources": {"requests": {"cpu": "10m", "memory": "48Mi"},
        "limits": {"cpu": "200m", "memory": "256Mi"}}}'
  local affinity='null'
  if [ "$replicas" = 2 ]; then
    affinity="{\"podAntiAffinity\": {\"preferredDuringSchedulingIgnoredDuringExecution\": [
      {\"weight\": 100, \"podAffinityTerm\": {\"topologyKey\": \"kubernetes.io/hostname\",
        \"labelSelector\": {\"matchLabels\": $SELECTOR}}}]}}"
  fi
  same "$name: the Pod" "$(printf '%s' "$pod" | jq -c '{keys: keys, serviceAccountName,
      automountServiceAccountToken, securityContext, containers: (.containers | length),
      affinity}')" \
    "{\"keys\": [$([ "$replicas" = 2 ] && printf '"affinity", ')\"automountServiceAccountToken\",
        \"containers\", \"securityContext\", \"serviceAccountName\"],
      \"serviceAccountName\": \"kurita\", \"automountServiceAccountToken\": true,
      \"securityContext\": {\"runAsNonRoot\": true, \"runAsUser\": 65532, \"runAsGroup\": 65532,
        \"seccompProfile\": {\"type\": \"RuntimeDefault\"}},
      \"containers\": 1, \"affinity\": $affinity}"
  same "$name: the Deployment's spec" "$(printf '%s' "$deploy" | jq -c '.spec | {replicas,
      strategy, revisionHistoryLimit, selector, labels: .template.metadata.labels}')" \
    "{\"replicas\": $replicas, \"strategy\": {\"type\": \"Recreate\"}, \"revisionHistoryLimit\": 3,
      \"selector\": {\"matchLabels\": $SELECTOR}, \"labels\": $SELECTOR}"

  # The PodDisruptionBudget, with two replicas.
  if [ "$replicas" = 2 ]; then
    same "$name: the PodDisruptionBudget" \
      "$(q "$json" '.[] | select(.kind == "PodDisruptionBudget") | .spec')" \
      "{\"maxUnavailable\": 1, \"unhealthyPodEvictionPolicy\": \"AlwaysAllow\",
        \"selector\": {\"matchLabels\": $SELECTOR}}"
  fi

  # The NetworkPolicy.
  if [ "$np" = on ]; then
    same "$name: the NetworkPolicy" \
      "$(q "$json" '.[] | select(.kind == "NetworkPolicy") | .spec')" \
      "{\"podSelector\": {\"matchLabels\": $SELECTOR}, \"policyTypes\": [\"Ingress\", \"Egress\"],
        \"ingress\": [{\"ports\": [{\"port\": 9090, \"protocol\": \"TCP\"}]}],
        \"egress\": [
          {\"to\": [{\"ipBlock\": {\"cidr\": \"192.0.2.1/32\"}},
                    {\"ipBlock\": {\"cidr\": \"2001:db8::1/128\"}}],
           \"ports\": [{\"port\": 6443, \"protocol\": \"TCP\"}]}]}"
  fi

  # The Service.
  same "$name: the Service" "$(q "$json" '.[] | select(.kind == "Service") | .spec')" \
    "{\"type\": \"ClusterIP\", \"selector\": $SELECTOR,
      \"ports\": [{\"name\": \"metrics\", \"port\": 9090, \"targetPort\": \"metrics\",
        \"protocol\": \"TCP\"}]}"

  # The CustomResourceDefinition and its reader.
  local crd
  crd=$(q "$json" '.[] | select(.kind == "CustomResourceDefinition")')
  if [ "$(printf '%s' "$crd" | jq -S -c '.spec.versions[0].schema.openAPIV3Schema')" != \
    "$(jq -S -c . "$SCHEMA")" ]; then
    fail "$name: the CustomResourceDefinition's schema is not the schema file's"
  fi
  same "$name: the CustomResourceDefinition" "$(printf '%s' "$crd" | jq -c '{
      annotations: .metadata.annotations, spec: (.spec | .versions |= map(del(.schema)))}')" \
    '{"annotations": null, "spec": {"group": "kurita.fedeam.com", "scope": "Namespaced",
      "names": {"kind": "Remediation", "listKind": "RemediationList", "plural": "remediations",
        "singular": "remediation"},
      "conversion": {"strategy": "None"},
      "versions": [{"name": "v1alpha1", "served": true, "storage": true,
        "subresources": {"status": {}},
        "additionalPrinterColumns": [
          {"name": "Detection", "type": "string", "jsonPath": ".spec.incident.detection"},
          {"name": "Kind", "type": "string", "jsonPath": ".spec.target.kind"},
          {"name": "Target", "type": "string", "jsonPath": ".spec.target.name"},
          {"name": "Action", "type": "string", "jsonPath": ".spec.action"},
          {"name": "Reason", "type": "string", "jsonPath": ".spec.reason"},
          {"name": "Age", "type": "date", "jsonPath": ".metadata.creationTimestamp"}]}]}}'
  # The reader, as kausa's check_reader: aggregated to view, and to nothing else.
  same "$name: the reader ClusterRole" \
    "$(q "$json" '.[] | select(.kind == "ClusterRole" and
      .metadata.name == "kurita-remediation-reader") | {rules, aggregate: (.metadata.labels
      | with_entries(select(.key | startswith("rbac.authorization.k8s.io/"))))}')" \
    "{\"rules\": $READER_RULES,
      \"aggregate\": {\"rbac.authorization.k8s.io/aggregate-to-view\": \"true\"}}"
  passed "$since" "$name"
}

# --- Lint ---------------------------------------------------------------------------------------

# lint ARGS...: helm lint --strict of the chart with ARGS.
lint() {
  if "$HELM" lint --strict "$CHART" "$@" >"$WORK/lint" 2>&1; then
    ok "helm lint --strict $*"
  else
    fail "helm lint --strict $*: $(cat "$WORK/lint")"
  fi
}
lint --set rbac.scope=cluster
lint --set rbac.scope=namespaced --set 'rbac.namespaces={team-a}'
lint --set rbac.scope=cluster --set replicaCount=2 "${NP_ON[@]}"
# A bare helm lint is not checked: lint renders in lint mode, where fail is logged as [INFO] and
# does not fail the lint (Helm 3.16.1). helm template refuses (below).

# --- The matrix ---------------------------------------------------------------------------------

MARKERS='example.com/managed-by,team_owner'
NAMESPACES='team-a,team-b,team-c'
for scope in cluster namespaced; do
  list=''
  if [ "$scope" = namespaced ]; then list=$NAMESPACES; fi
  for replicas in 1 2; do
    for np in off on; do
      check_render "$scope-r$replicas-np-$np" "$scope" "$replicas" "$np" '' "$list"
      check_render "$scope-r$replicas-np-$np-markers" "$scope" "$replicas" "$np" "$MARKERS" \
        "$list"
    done
  done
done
check_render namespaced-one namespaced 1 off '' team-a
# The release namespace among the watched ones: its Role kurita beside the Lease's kurita-leader.
check_render namespaced-own namespaced 1 off '' "team-a,$NAMESPACE"

# Both scopes grant the same rules, whatever else changes.
since=$FAILURES
for file in "$WORK"/rules-*; do
  cmp -s "$WORK/rules-cluster-r1-np-off" "$file" ||
    fail "the rules of ${file#"$WORK"/rules-} differ from those of cluster-r1-np-off"
done
passed "$since" "both scopes, every replica count and NetworkPolicy render the same rules"

# The default values: the chart's own values.yaml with only the scope set renders the matrix's
# first case; with no scope it refuses (below).
since=$FAILURES
render "$WORK/default" --set rbac.scope=cluster || fail "the default does not render"
render "$WORK/explicit" --set rbac.scope=cluster --set replicaCount=1 \
  --set remediations.days=7 --set networkPolicy.enabled=false || fail "explicit defaults"
cmp -s "$WORK/default" "$WORK/explicit" ||
  fail "the defaults are not replicaCount=1, remediations.days=7, networkPolicy.enabled=false"
cmp -s "$WORK/default" "$WORK/render-cluster-r1-np-off" ||
  fail "the default differs from cluster-r1-np-off"
passed "$since" "the defaults"

# --- Values that change one field ---------------------------------------------------------------

# one_field NAME FILTER EXPECTED ARGS...: renders with rbac.scope=cluster and ARGS, and FILTER over
# the documents gives EXPECTED.
one_field() {
  local name=$1 filter=$2 expected=$3
  shift 3
  local out="$WORK/field-$name"
  if ! render "$out" --set rbac.scope=cluster "$@"; then
    fail "$name does not render: $(cat "$out.err")"
    return 0
  fi
  if ! to_json "$out" "$out.json"; then
    fail "$name: the render is not valid YAML"
    return 0
  fi
  local since=$FAILURES
  same "$name" "$(q "$out.json" "$filter")" "$expected"
  passed "$since" "$name"
}
ARGS_OF='.[] | select(.kind == "Deployment") | .spec.template.spec.containers[0].args'

# Namespaces YAML would read as a number or a boolean stay strings in the arguments and in the
# namespace of each Role and RoleBinding, in order and with their type.
one_field ambiguous-namespaces "{args: [$ARGS_OF | . as \$a | range(length)
  | select(\$a[.] == \"--namespace\") | \$a[. + 1] | [., type]], objects: [.[]
  | select((.kind == \"Role\" or .kind == \"RoleBinding\") and .metadata.name == \"kurita\")
  | [.kind, .metadata.namespace, (.metadata.namespace | type)]]}" \
  '{"args": [["123", "string"], ["true", "string"], ["on", "string"]], "objects": [
  ["Role", "123", "string"], ["Role", "true", "string"], ["Role", "on", "string"],
  ["RoleBinding", "123", "string"], ["RoleBinding", "true", "string"],
  ["RoleBinding", "on", "string"]]}' --set rbac.scope=namespaced \
  --set-string 'rbac.namespaces={123,true,on}'
IMAGE_OF='.[] | select(.kind == "Deployment") | .spec.template.spec.containers[0].image'
DIGEST="sha256:$(printf '%064d' 0 | tr 0 a)"
one_field days-1 "$ARGS_OF" "[\"run\", \"--leader-lease\", \"$NAMESPACE/kurita-leader\",
  \"--remediation-days\", \"1\", \"--metrics-address\", \"[::]:9090\"]" --set remediations.days=1
one_field days-65535 "$ARGS_OF" "[\"run\", \"--leader-lease\", \"$NAMESPACE/kurita-leader\",
  \"--remediation-days\", \"65535\", \"--metrics-address\", \"[::]:9090\"]" \
  --set remediations.days=65535
one_field digest "$IMAGE_OF" "\"ghcr.io/fedeam/kurita@$DIGEST\"" --set "image.digest=$DIGEST" \
  --set image.tag=9.9.9
one_field tag "$IMAGE_OF" '"registry.example.com/kurita:1.2.3"' \
  --set image.repository=registry.example.com/kurita --set image.tag=1.2.3
one_field pull-policy '.[] | select(.kind == "Deployment")
  | .spec.template.spec.containers[0].imagePullPolicy' '"Always"' --set image.pullPolicy=Always
AFFINITY='{"nodeAffinity": {"requiredDuringSchedulingIgnoredDuringExecution": {"nodeSelectorTerms":
  [{"matchExpressions": [{"key": "example.com/pool", "operator": "In", "values": ["a"]}]}]}}}'
one_field affinity-replaces-spread \
  '.[] | select(.kind == "Deployment") | .spec.template.spec.affinity' "$AFFINITY" \
  --set replicaCount=2 --set-json "affinity=$(printf '%s' "$AFFINITY" | jq -c .)"
PEERS='[{"namespaceSelector": {"matchLabels": {"kubernetes.io/metadata.name": "monitoring"}}}]'
one_field metrics-from '.[] | select(.kind == "NetworkPolicy") | .spec.ingress' \
  "[{\"ports\": [{\"port\": 9090, \"protocol\": \"TCP\"}], \"from\": $PEERS}]" \
  "${NP_ON[@]}" --set-json "networkPolicy.metricsFrom=$PEERS"
one_field api-server-port '.[] | select(.kind == "NetworkPolicy") | .spec.egress[0].ports' \
  '[{"port": 443, "protocol": "TCP"}]' "${NP_ON[@]}" --set networkPolicy.apiServer.port=443
one_field service-account '[.[] | select(.kind == "ServiceAccount" or .kind == "Deployment" or
  .kind == "RoleBinding" or .kind == "ClusterRoleBinding") | if .kind == "ServiceAccount" then
  .metadata.name elif .kind == "Deployment" then .spec.template.spec.serviceAccountName else
  .subjects[0].name end] | unique' '["kurita-sa"]' --set serviceAccount.name=kurita-sa
one_field scheduling '.[] | select(.kind == "Deployment") | .spec.template | {labels:
  .metadata.labels, annotations: .metadata.annotations, nodeSelector: .spec.nodeSelector,
  tolerations: .spec.tolerations, imagePullSecrets: .spec.imagePullSecrets}' \
  '{"labels": {"app.kubernetes.io/name": "kurita", "app.kubernetes.io/instance": "kurita",
     "example.com/team": "a"}, "annotations": {"example.com/note": "b"},
    "nodeSelector": {"kubernetes.io/arch": "arm64"},
    "tolerations": [{"key": "example.com/dedicated", "operator": "Exists"}],
    "imagePullSecrets": [{"name": "registry"}]}' \
  --set-json 'podLabels={"example.com/team": "a"}' \
  --set-json 'podAnnotations={"example.com/note": "b"}' \
  --set-json 'nodeSelector={"kubernetes.io/arch": "arm64"}' \
  --set-json 'tolerations=[{"key": "example.com/dedicated", "operator": "Exists"}]' \
  --set-json 'imagePullSecrets=[{"name": "registry"}]'
# Another release name: every name follows the full name, the Lease's argument too.
RELEASE_NAME=prod one_field release-name "[.[] | .metadata.name] + [${ARGS_OF}[2]] | unique" \
  "[\"$NAMESPACE/prod-kurita-leader\", \"prod-kurita\", \"prod-kurita-leader\",
    \"prod-kurita-metrics\", \"prod-kurita-remediation-reader\",
    \"remediations.kurita.fedeam.com\"]"

# The longest release name Helm takes (53): the full name is cut at 55, so the metrics Service's
# name fits a Service's 63 characters, and every other name fits 253.
R53=$(printf '%053d' 0 | tr 0 r)
F55="$R53-k"
RELEASE_NAME=$R53 one_field release-name-53 "{names: ([.[] | .metadata.name] | unique),
  over: [.[] | select(if .kind == \"Service\" then (.metadata.name | length) > 63
    else (.metadata.name | length) > 253 end) | .metadata.name]}" \
  "{\"names\": [\"remediations.kurita.fedeam.com\", \"$F55\", \"$F55-leader\", \"$F55-metrics\",
    \"$F55-remediation-reader\"], \"over\": []}"
# A release name of 53 that holds kurita is the full name, and its Service's name is 61.
K53="kurita-$(printf '%046d' 0 | tr 0 r)"
RELEASE_NAME=$K53 one_field release-name-kurita-53 '[.[] | select(.kind == "Service")
  | .metadata.name | length]' '[61]'

# Numbers from a values file are float64: they render as whole numbers.
since=$FAILURES
printf '%s\n' 'rbac:' '  scope: cluster' 'replicaCount: 2' 'remediations:' '  days: 30' \
  >"$WORK/floats.yaml"
if render "$WORK/floats" -f "$WORK/floats.yaml" && to_json "$WORK/floats" "$WORK/floats.json"; then
  same "values file: the replicas" "$(q "$WORK/floats.json" '.[] | select(.kind == "Deployment")
    | .spec.replicas')" 2
  same "values file: the days" "$(q "$WORK/floats.json" "${ARGS_OF}[4]")" '"30"'
else
  fail "a values file with numbers does not render: $(cat "$WORK/floats.err")"
fi
passed "$since" "numbers from a values file"

# --- Hostile values that are rendered as they are -----------------------------------------------

# inert NAME ARGS...: renders with rbac.scope=cluster and ARGS, gives exactly the default objects,
# and no Secret; HOSTILE (a jq filter) must give true over the documents.
HOSTILE_TEXT='a\"b\n---\nkind: Secret\nmetadata:\n  name: s\n{{ .Release.Name }}'
inert() {
  local name=$1
  shift
  local out="$WORK/inert-$name" since=$FAILURES
  if ! render "$out" --set rbac.scope=cluster "$@"; then
    fail "inert/$name does not render: $(cat "$out.err")"
    return 0
  fi
  if ! to_json "$out" "$out.json"; then
    fail "inert/$name: the render is not valid YAML"
    return 0
  fi
  check_objects "inert/$name" "$out.json" cluster 1 off kurita
  [ "$(q "$out.json" "$HOSTILE")" = true ] || fail "inert/$name: the value is not kept as it is"
  passed "$since" "inert/$name"
}
HOSTILE='[.[] | select(.kind == "Deployment")][0].spec.template.metadata.annotations.x
  == "a\"b\n---\nkind: Secret\nmetadata:\n  name: s\n{{ .Release.Name }}"' \
  inert pod-annotation --set-json "podAnnotations={\"x\": \"$HOSTILE_TEXT\"}"
HOSTILE='[.[] | select(.kind == "ServiceAccount")][0].metadata.annotations.x
  == "a\"b\n---\nkind: Secret\nmetadata:\n  name: s\n{{ .Release.Name }}"' \
  inert service-account-annotation \
  --set-json "serviceAccount.annotations={\"x\": \"$HOSTILE_TEXT\"}"
HOSTILE='[.[] | select(.kind == "Deployment")][0].spec.template.spec.containers[0].image
  == "a\"b\n---\nkind: Secret\nmetadata:\n  name: s\n{{ .Release.Name }}:0.1.0-dev"' \
  inert image-repository --set-json "image.repository=\"$HOSTILE_TEXT\""
HOSTILE='[.[] | select(.kind == "Deployment")][0].spec.template.spec.nodeSelector.x
  == "a\"b\n---\nkind: Secret\nmetadata:\n  name: s\n{{ .Release.Name }}"' \
  inert node-selector --set-json "nodeSelector={\"x\": \"$HOSTILE_TEXT\"}"
HOSTILE='[.[] | select(.kind == "Deployment")][0].spec.template.spec.containers[0].resources
  .limits.memory == "a\"b\n---\nkind: Secret\nmetadata:\n  name: s\n{{ .Release.Name }}"' \
  inert resources --set-json "resources={\"limits\": {\"memory\": \"$HOSTILE_TEXT\"}}"

# --- NOTES.txt ----------------------------------------------------------------------------------

# NOTES.txt is not part of helm template's output: a copy of the chart renders it as a string.
NOTES_CHART="$WORK/notes/kurita"
mkdir -p "$WORK/notes"
cp -R "$CHART" "$NOTES_CHART"
{
  echo '{{- define "kurita.notesCheck" }}'
  cat "$CHART/templates/NOTES.txt"
  echo '{{- end }}'
  echo 'notes: {{ include "kurita.notesCheck" . | toJson }}'
} >"$NOTES_CHART/templates/zz-notes-check.yaml"

# notes OUT ARGS...: the rendered NOTES.txt, as text.
notes() {
  local out=$1
  shift
  CHART_DIR=$NOTES_CHART render "$out.raw" --show-only templates/zz-notes-check.yaml "$@" || {
    fail "NOTES.txt does not render with $*: $(cat "$out.raw.err")"
    : >"$out"
    return 0
  }
  sed -n 's/^notes: //p' "$out.raw" | jq -r . >"$out"
}

# has_line NAME FILE LINE...: FILE has each LINE exactly.
has_line() {
  local name=$1 file=$2 line
  shift 2
  for line in "$@"; do grep -qxF -- "$line" "$file" || fail "$name: lacks the line '$line'"; done
}

# The lines over 100 characters, built in pieces.
SCOPE_CLUSTER="Scope: cluster (rbac.scope=cluster). kurita reads kausa's Incidents,"
SCOPE_CLUSTER+=" the workloads they name,"
NO_IMAGE="No release of kurita exists yet, so no image is published:"
NO_IMAGE+=" until one is, set image.repository"
SCOPE_NAMESPACED="Scope: namespaced (rbac.scope=namespaced). kurita reads kausa's Incidents,"
SCOPE_NAMESPACED+=" the workloads they"
STANDBY="$NAMESPACE/kurita-leader proposes. The other is a standby that takes over if it stops."
STANDBY+=" See the holder with:"

since=$FAILURES
notes "$WORK/notes-cluster" --set rbac.scope=cluster
has_line notes/cluster "$WORK/notes-cluster" \
  "$SCOPE_CLUSTER" \
  '  kubectl get remediations -A' \
  "  kubectl -n $NAMESPACE get lease kurita-leader -o jsonpath='{.spec.holderIdentity}'" \
  "$NAMESPACE/kurita-leader proposes. See the holder with:" \
  '7 days old or more (remediations.days):' \
  "$NO_IMAGE"
grep -q 'standby' "$WORK/notes-cluster" && fail "notes/cluster: names a standby with one replica"
grep -q -- '-n team' "$WORK/notes-cluster" && fail "notes/cluster: names a namespace"
check_text notes/cluster "$WORK/notes-cluster"
passed "$since" "notes/cluster"

since=$FAILURES
notes "$WORK/notes-namespaced" --set rbac.scope=namespaced --set "rbac.namespaces={$NAMESPACES}" \
  --set replicaCount=2 --set remediations.days=1
has_line notes/namespaced "$WORK/notes-namespaced" \
  "$SCOPE_NAMESPACED" \
  '  team-a' '  team-b' '  team-c' \
  '  kubectl get remediations -n team-a' '  kubectl get remediations -n team-b' \
  '  kubectl get remediations -n team-c' \
  "$STANDBY" \
  '1 day old or more (remediations.days):'
grep -q -- 'remediations -A' "$WORK/notes-namespaced" &&
  fail "notes/namespaced: names every namespace"
check_text notes/namespaced "$WORK/notes-namespaced"
passed "$since" "notes/namespaced"

# --- The chart's metadata -----------------------------------------------------------------------

since=$FAILURES
cargo_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -n 1)
[ -n "$cargo_version" ] || fail "metadata: no version in Cargo.toml"
has_line metadata "$CHART/Chart.yaml" 'apiVersion: v2' 'name: kurita' 'type: application' \
  "version: $cargo_version" "appVersion: $cargo_version" 'kubeVersion: ">=1.32.0-0"' \
  'home: https://github.com/fedeam/kurita' '  - https://github.com/fedeam/kurita' \
  '  - name: FedeAM' '    url: https://github.com/fedeam'
grep -q '^ *email:' "$CHART/Chart.yaml" && fail "metadata: Chart.yaml names an email"
grep -q 'artifacthub' "$CHART/Chart.yaml" &&
  fail "metadata: Chart.yaml has Artifact Hub annotations"
[ ! -e "$CHART/crds" ] || fail "metadata: the chart has a crds/ directory"
check_text metadata/Chart.yaml "$CHART/Chart.yaml"
check_text metadata/values.yaml "$CHART/values.yaml"
check_text metadata/README.md "$CHART/README.md"
for file in "$CHART"/templates/*; do check_text "metadata/${file#"$CHART"/}" "$file"; done
passed "$since" "the chart's metadata"

# --- Refusals -----------------------------------------------------------------------------------

# refuse NAME MESSAGE ARGS...: helm template fails, and its error contains MESSAGE exactly.
refuse() {
  local name=$1 message=$2
  shift 2
  local out="$WORK/refuse-$name"
  if render "$out" "$@"; then
    fail "refusal/$name renders; expected: $message"
  elif grep -qi 'nil pointer' "$out.err"; then
    fail "refusal/$name fails with a nil-pointer error: $(cat "$out.err")"
  elif ! grep -qF -- "$message" "$out.err"; then
    fail "refusal/$name: expected '$message', got: $(cat "$out.err")"
  else
    ok "refusal/$name"
  fi
}

NOT_SET='rbac.scope is not set: set rbac.scope=cluster to let kurita read and record in every namespace, or rbac.scope=namespaced with rbac.namespaces'
NEEDS_LIST='rbac.scope=namespaced needs rbac.namespaces: the namespaces kurita may read and record in'
CLUSTER_LIST='rbac.namespaces is set but rbac.scope is cluster, which grants every namespace: set rbac.scope=namespaced'
not_a_name() {
  echo "rbac.namespaces: '$1' is not a namespace name (lowercase letters, digits and '-', at most 63 characters)"
}
not_replicas() {
  echo "replicaCount must be 1 or 2, not '$1': a second replica is a standby that takes over through a Lease (docs/adr/0006-security-model-and-action-catalog.md point 10)"
}
not_days() { echo "remediations.days must be a whole number of days from 1 to 65535, not '$1'"; }
not_a_key() {
  echo "gitops.extraMarkers: '$1' is not a label or annotation key (an optional DNS subdomain and '/', then at most 63 letters, digits, '-', '_' and '.', starting and ending with a letter or digit)"
}
NO_CIDRS='networkPolicy.apiServer.cidrs is required with networkPolicy.enabled: without it kurita cannot reach the API server'
LONG63=$(printf '%063d' 0 | tr 0 a)
LONG64="${LONG63}a"
PREFIX254="$(printf '%0126d' 0 | tr 0 a).$(printf '%0127d' 0 | tr 0 b)"
PREFIX253="${PREFIX254%?}"
NAMES32=$(seq -f 'team-%g' 1 32 | paste -sd, -)
CLUSTER=(--set rbac.scope=cluster)

# rbac, as kausa's.
refuse defaults "$NOT_SET"
refuse rbac-null "$NOT_SET" --set rbac=null
refuse scope-null "$NOT_SET" --set rbac.scope=null
refuse scope-empty "$NOT_SET" --set rbac.scope=
refuse scope-unset-with-list "$NOT_SET" --set 'rbac.namespaces={a}'
refuse scope-all "rbac.scope must be cluster or namespaced, not 'all'" --set rbac.scope=all
refuse scope-capital "rbac.scope must be cluster or namespaced, not 'Cluster'" \
  --set rbac.scope=Cluster
refuse rbac-not-a-map 'rbac must be a map with scope and namespaces' --set rbac=cluster
refuse namespaced-no-list "$NEEDS_LIST" --set rbac.scope=namespaced
refuse namespaced-null-list "$NEEDS_LIST" --set rbac.scope=namespaced --set rbac.namespaces=null
refuse namespaced-empty-list "$NEEDS_LIST" --set rbac.scope=namespaced \
  --set-json 'rbac.namespaces=[]'
refuse namespaces-not-a-list 'rbac.namespaces must be a list of namespace names' \
  --set rbac.scope=namespaced --set rbac.namespaces=team-a
refuse empty-braces "$(not_a_name '')" --set rbac.scope=namespaced --set 'rbac.namespaces={}'
refuse cluster-with-list "$CLUSTER_LIST" --set rbac.scope=cluster --set 'rbac.namespaces={a}'
refuse capital "$(not_a_name Shop)" --set rbac.scope=namespaced --set 'rbac.namespaces={Shop}'
refuse too-long "$(not_a_name "$LONG64")" --set rbac.scope=namespaced \
  --set "rbac.namespaces={$LONG64}"
refuse leading-dash "$(not_a_name -a)" --set rbac.scope=namespaced --set 'rbac.namespaces={-a}'
refuse trailing-dash "$(not_a_name a-)" --set rbac.scope=namespaced --set 'rbac.namespaces={a-}'
refuse underscore "$(not_a_name a_b)" --set rbac.scope=namespaced --set 'rbac.namespaces={a_b}'
refuse dot "$(not_a_name a.b)" --set rbac.scope=namespaced --set 'rbac.namespaces={a.b}'
refuse twice "rbac.namespaces: 'a' is listed twice" --set rbac.scope=namespaced \
  --set 'rbac.namespaces={a,a}'
refuse twice-later "rbac.namespaces: 'b' is listed twice" --set rbac.scope=namespaced \
  --set 'rbac.namespaces={b,c,b}'
refuse too-many "rbac.namespaces lists 33 namespaces; kurita watches at most 32 (use rbac.scope=cluster instead)" \
  --set rbac.scope=namespaced --set "rbac.namespaces={$NAMES32,team-33}"
# Hostile namespace names: refused before anything renders them.
refuse namespace-quote "$(not_a_name 'a"b')" --set rbac.scope=namespaced \
  --set-json 'rbac.namespaces=["a\"b"]'
refuse namespace-newline "kind: Secret' is not a namespace name" --set rbac.scope=namespaced \
  --set-json 'rbac.namespaces=["a\nkind: Secret"]'
refuse namespace-template "$(not_a_name '{{ .Release.Name }}')" --set rbac.scope=namespaced \
  --set-json 'rbac.namespaces=["{{ .Release.Name }}"]'
refuse namespace-separator "$(not_a_name '---')" --set rbac.scope=namespaced \
  --set-json 'rbac.namespaces=["---"]'
refuse namespace-trailing-newline "rbac.namespaces: 'a" --set rbac.scope=namespaced \
  --set-json 'rbac.namespaces=["a\n"]'
# The order: the scope, then the list against the scope, the names, the repeats and the count,
# then the other values.
refuse order-scope-first "$NOT_SET" --set replicaCount=3
refuse order-value-before-list "rbac.scope must be cluster or namespaced, not 'all'" \
  --set rbac.scope=all --set 'rbac.namespaces={Shop}'
refuse order-cluster-list-before-names "$CLUSTER_LIST" --set rbac.scope=cluster \
  --set 'rbac.namespaces={Shop}'
refuse order-names-before-repeats "$(not_a_name Shop)" --set rbac.scope=namespaced \
  --set 'rbac.namespaces={Shop,a,a}'
refuse order-names-before-count "$(not_a_name Shop)" --set rbac.scope=namespaced \
  --set "rbac.namespaces={$NAMES32,Shop}"
refuse order-repeats-before-count "rbac.namespaces: 'team-1' is listed twice" \
  --set rbac.scope=namespaced --set "rbac.namespaces={$NAMES32,team-1}"
refuse order-rbac-before-days "$NEEDS_LIST" --set rbac.scope=namespaced --set remediations.days=0

# replicaCount.
for replicas in 0 3 -1 1.5 two; do
  refuse "replicas-$replicas" "$(not_replicas "$replicas")" "${CLUSTER[@]}" \
    --set "replicaCount=$replicas"
done
refuse replicas-string-2x "$(not_replicas 2x)" "${CLUSTER[@]}" --set-string replicaCount=2x
refuse replicas-namespaced "$(not_replicas 3)" --set rbac.scope=namespaced \
  --set 'rbac.namespaces={a}' --set replicaCount=3

# remediations.days.
for days in 0 -1 65536 100000 1000000 7.5 abc true; do
  refuse "days-$days" "$(not_days "$days")" "${CLUSTER[@]}" --set "remediations.days=$days"
done
refuse days-string "$(not_days 7d)" "${CLUSTER[@]}" --set-string remediations.days=7d
refuse days-leading-zero "$(not_days 07)" "${CLUSTER[@]}" --set-string remediations.days=07
printf '%s\n' 'remediations:' '  days: 1000000' >"$WORK/days-float.yaml"
refuse days-float-from-file "$(not_days 1e+06)" "${CLUSTER[@]}" -f "$WORK/days-float.yaml"
refuse remediations-not-a-map 'remediations must be a map with days' "${CLUSTER[@]}" \
  --set remediations=7

# gitops.extraMarkers.
refuse markers-not-a-list 'gitops.extraMarkers must be a list of label or annotation keys' \
  "${CLUSTER[@]}" --set gitops.extraMarkers=team
refuse gitops-not-a-map 'gitops must be a map with extraMarkers' "${CLUSTER[@]}" \
  --set gitops=team
refuse marker-twice "gitops.extraMarkers: 'team' is listed twice" "${CLUSTER[@]}" \
  --set 'gitops.extraMarkers={team,example.com/x,team}'
refuse marker-empty "$(not_a_key '')" "${CLUSTER[@]}" --set-json 'gitops.extraMarkers=[""]'
refuse marker-name-too-long "$(not_a_key "$LONG64")" "${CLUSTER[@]}" \
  --set "gitops.extraMarkers={$LONG64}"
refuse marker-prefix-too-long "$(not_a_key "$PREFIX254/a")" "${CLUSTER[@]}" \
  --set "gitops.extraMarkers={$PREFIX254/a}"
refuse marker-empty-prefix "$(not_a_key '/a')" "${CLUSTER[@]}" --set 'gitops.extraMarkers={/a}'
refuse marker-empty-name "$(not_a_key 'example.com/')" "${CLUSTER[@]}" \
  --set 'gitops.extraMarkers={example.com/}'
refuse marker-two-slashes "$(not_a_key 'example.com/a/b')" "${CLUSTER[@]}" \
  --set 'gitops.extraMarkers={example.com/a/b}'
refuse marker-capital-prefix "$(not_a_key 'Example.com/a')" "${CLUSTER[@]}" \
  --set 'gitops.extraMarkers={Example.com/a}'
refuse marker-leading-dash "$(not_a_key '-a')" "${CLUSTER[@]}" --set 'gitops.extraMarkers={-a}'
refuse marker-trailing-dot "$(not_a_key 'a.')" "${CLUSTER[@]}" --set 'gitops.extraMarkers={a.}'
refuse marker-space "$(not_a_key 'a b')" "${CLUSTER[@]}" --set-json 'gitops.extraMarkers=["a b"]'
refuse marker-quote "$(not_a_key 'a"b')" "${CLUSTER[@]}" --set-json 'gitops.extraMarkers=["a\"b"]'
refuse marker-newline "kind: Secret' is not a label or annotation key" "${CLUSTER[@]}" \
  --set-json 'gitops.extraMarkers=["a\nkind: Secret"]'
refuse marker-trailing-newline "gitops.extraMarkers: 'a" "${CLUSTER[@]}" \
  --set-json 'gitops.extraMarkers=["a\n"]'
refuse marker-template "$(not_a_key '{{ .Release.Name }}')" "${CLUSTER[@]}" \
  --set-json 'gitops.extraMarkers=["{{ .Release.Name }}"]'
refuse marker-separator "$(not_a_key '---')" "${CLUSTER[@]}" \
  --set-json 'gitops.extraMarkers=["---"]'
MARKERS16=$(seq -f 'm%g' 1 16 | paste -sd, -)
refuse markers-17 "gitops.extraMarkers lists 17 keys; kurita takes at most 16 extra marker keys" \
  "${CLUSTER[@]}" --set "gitops.extraMarkers={$MARKERS16,m17}"
refuse order-marker-repeats-before-count "gitops.extraMarkers: 'm1' is listed twice" \
  "${CLUSTER[@]}" --set "gitops.extraMarkers={$MARKERS16,m1}"
# 16 markers, the binary's bound, are accepted, in order.
one_field markers-16 "[$ARGS_OF | . as \$a | range(length) | select(\$a[.] == \"--gitops-marker\")
  | \$a[. + 1]]" "$(seq -f 'm%g' 1 16 | jq -R . | jq -s -c .)" \
  --set "gitops.extraMarkers={$MARKERS16}"
# The bounds of a key are accepted: a name of 63, a prefix of 253, and '_' and '.' inside.
one_field marker-bounds "$ARGS_OF | [.[] | select(startswith(\"--\") | not)] | .[2:]" \
  "[\"7\", \"$LONG63\", \"$PREFIX253/a\", \"a_b.c-d\", \"A\", \"1\", \"[::]:9090\"]" \
  --set "gitops.extraMarkers={$LONG63,$PREFIX253/a,a_b.c-d,A,1}"
# Every bound of kurita run at once, for tests/chart.rs: 32 namespaces of 63 characters, 16
# markers with a prefix of 253 and a name of 63, 65535 days and the longest release name.
BOUND_NAMESPACES=()
for i in $(seq -w 1 32); do BOUND_NAMESPACES+=("n$i${LONG63:3}"); done
NAME63="Z$(printf 'a-_.%.0s' $(seq 15))9z"
BOUND_MARKERS=("$PREFIX253/$NAME63")
for i in $(seq 1 15); do BOUND_MARKERS+=("m$i.example.com/K_$i.x"); done
BOUND_ARGS=(run --leader-lease "$NAMESPACE/$F55-leader")
for ns in "${BOUND_NAMESPACES[@]}"; do BOUND_ARGS+=(--namespace "$ns"); done
BOUND_ARGS+=(--remediation-days 65535)
for marker in "${BOUND_MARKERS[@]}"; do BOUND_ARGS+=(--gitops-marker "$marker"); done
BOUND_ARGS+=(--metrics-address '[::]:9090')
RELEASE_NAME=$R53 one_field bounds "$ARGS_OF" \
  "$(printf '%s\n' "${BOUND_ARGS[@]}" | jq -R . | jq -s -c .)" --set rbac.scope=namespaced \
  --set "rbac.namespaces={$(IFS=,; echo "${BOUND_NAMESPACES[*]}")}" \
  --set "gitops.extraMarkers={$(IFS=,; echo "${BOUND_MARKERS[*]}")}" --set remediations.days=65535

# The image.
refuse image-null 'image.repository is required' "${CLUSTER[@]}" --set image=null
IMAGE_MAP='image must be a map with repository, tag, digest and pullPolicy'
refuse image-string "$IMAGE_MAP" "${CLUSTER[@]}" --set image=a
printf '%s\n' 'image: [a]' >"$WORK/image-list.yaml"
refuse image-list "$IMAGE_MAP" "${CLUSTER[@]}" -f "$WORK/image-list.yaml"
refuse image-no-repository 'image.repository is required' "${CLUSTER[@]}" --set image.repository=
refuse digest "image.digest must be sha256: and 64 lowercase hexadecimal digits, not 'sha256:abc'" \
  "${CLUSTER[@]}" --set image.digest=sha256:abc
refuse tag-newline "image.tag must be an image tag (letters, digits, '_', '.' and '-', at most 128 characters), not 'a" \
  "${CLUSTER[@]}" --set-json 'image.tag="a\nkind: Secret"'
refuse tag-colon "image.tag must be an image tag (letters, digits, '_', '.' and '-', at most 128 characters), not 'a:b'" \
  "${CLUSTER[@]}" --set image.tag=a:b
# A tag that is not a string: from a values file, 1.10 is the number 1.1.
printf '%s\n' 'image:' '  tag: 1.10' >"$WORK/tag-float.yaml"
TAG_FLOAT="image.tag must be a string, not '1.1': quote it in a values file or pass it with"
TAG_FLOAT+=" --set-string, since YAML reads a tag such as 1.10 as the number 1.1"
refuse tag-float-from-file "$TAG_FLOAT" \
  "${CLUSTER[@]}" -f "$WORK/tag-float.yaml"
# The tag's bound: 128 characters are accepted, 129 refused.
TAG128=$(printf '%0128d' 0 | tr 0 t)
NOT_A_TAG="image.tag must be an image tag (letters, digits, '_', '.' and '-',"
NOT_A_TAG+=" at most 128 characters),"
refuse tag-129 "$NOT_A_TAG not '${TAG128}t'" "${CLUSTER[@]}" --set "image.tag=${TAG128}t"
one_field tag-128 "$IMAGE_OF" "\"ghcr.io/fedeam/kurita:$TAG128\"" --set "image.tag=$TAG128"
refuse pull-policy "image.pullPolicy must be Always, IfNotPresent or Never, not 'always'" \
  "${CLUSTER[@]}" --set image.pullPolicy=always

# The ServiceAccount.
refuse service-account-name "serviceAccount.name: 'A' is not a ServiceAccount name (lowercase letters, digits, '-' and '.')" \
  "${CLUSTER[@]}" --set serviceAccount.name=A
refuse service-account-newline "serviceAccount.name: 'a" "${CLUSTER[@]}" \
  --set-json 'serviceAccount.name="a\nkind: Secret"'
not_sa_string() {
  printf "serviceAccount.name must be a string, not '%s': %s" "$1" \
    "quote it in a values file or pass it with --set-string"
}
# The name's bound: 253 characters are accepted, 254 refused.
refuse service-account-254 'serviceAccount.name is longer than 253 characters' "${CLUSTER[@]}" \
  --set "serviceAccount.name=$PREFIX254"
one_field service-account-253 '[.[] | select(.kind == "ServiceAccount") | .metadata.name]' \
  "[\"$PREFIX253\"]" --set "serviceAccount.name=$PREFIX253"
refuse service-account-bool "$(not_sa_string true)" "${CLUSTER[@]}" --set serviceAccount.name=true
refuse service-account-number "$(not_sa_string 123)" "${CLUSTER[@]}" --set serviceAccount.name=123
# A name YAML would read as a number, given as a string, renders as a string everywhere.
one_field service-account-quoted '[.[] | select(.kind == "ServiceAccount" or .kind == "Deployment"
  or .kind == "RoleBinding" or .kind == "ClusterRoleBinding") | if .kind == "ServiceAccount" then
  .metadata.name elif .kind == "Deployment" then .spec.template.spec.serviceAccountName else
  .subjects[0].name end] | unique' '["123"]' --set-string serviceAccount.name=123
SA_MAP='serviceAccount must be a map with name and annotations'
refuse service-account-string "$SA_MAP" "${CLUSTER[@]}" --set serviceAccount=a
printf '%s\n' 'serviceAccount: [a]' >"$WORK/service-account-list.yaml"
refuse service-account-list "$SA_MAP" "${CLUSTER[@]}" -f "$WORK/service-account-list.yaml"
refuse service-account-annotations 'serviceAccount.annotations must be a map' "${CLUSTER[@]}" \
  --set serviceAccount.annotations=a

# The NetworkPolicy.
refuse np-no-cidrs "$NO_CIDRS" "${CLUSTER[@]}" --set networkPolicy.enabled=true
refuse np-empty-cidrs "$NO_CIDRS" "${CLUSTER[@]}" --set networkPolicy.enabled=true \
  --set-json 'networkPolicy.apiServer.cidrs=[]'
refuse np-namespaced-no-cidrs "$NO_CIDRS" --set rbac.scope=namespaced \
  --set 'rbac.namespaces={a}' --set networkPolicy.enabled=true
refuse np-enabled-string "networkPolicy.enabled must be true or false, not 'false'" \
  "${CLUSTER[@]}" --set-string networkPolicy.enabled=false
refuse np-enabled-yes "networkPolicy.enabled must be true or false, not 'yes'" "${CLUSTER[@]}" \
  --set networkPolicy.enabled=yes
not_a_cidr() {
  printf "networkPolicy.apiServer.cidrs: '%s' is not a CIDR %s" "$1" \
    "(an IPv4 or IPv6 address, '/' and a prefix length)"
}
n=0
for cidr in example.com 999.999.999.999/99 :/999 192.0.2.1/33 192.0.2.01/32 2001:db8::/129 \
  2001:db8:::1/64 2001:db8::1::1/128 2001:db8::g/64 1:2:3:4:5:6:7/64 192.0.2.1; do
  n=$((n + 1))
  refuse "np-cidr-$n" "$(not_a_cidr "$cidr")" "${CLUSTER[@]}" "${NP_ON[@]}" \
    --set "networkPolicy.apiServer.cidrs={$cidr}"
done
# Valid blocks of each family are accepted, as they are.
VALID_CIDRS=192.0.2.0/24,2001:db8::/32,::/0,0.0.0.0/0
VALID_CIDRS+=,2001:db8:0:0:0:0:0:1/128,::1/128,198.51.100.255/32
one_field np-cidrs-valid '[.[] | select(.kind == "NetworkPolicy") | .spec.egress[]
  | .to[]? | .ipBlock.cidr]' '["192.0.2.0/24", "2001:db8::/32", "::/0", "0.0.0.0/0",
  "2001:db8:0:0:0:0:0:1/128", "::1/128", "198.51.100.255/32"]' --set networkPolicy.enabled=true \
  --set "networkPolicy.apiServer.cidrs={$VALID_CIDRS}"
refuse np-cidr-newline "networkPolicy.apiServer.cidrs: '192.0.2.1/32" "${CLUSTER[@]}" \
  --set networkPolicy.enabled=true \
  --set-json 'networkPolicy.apiServer.cidrs=["192.0.2.1/32\nkind: Secret"]'
refuse np-cidrs-not-a-list 'networkPolicy.apiServer.cidrs must be a list of CIDRs' \
  "${CLUSTER[@]}" --set networkPolicy.enabled=true --set networkPolicy.apiServer.cidrs=192.0.2.1/32
for port in 0 65536 https 1.5; do
  refuse "np-port-$port" \
    "networkPolicy.apiServer.port must be a port from 1 to 65535, not '$port'" \
    "${CLUSTER[@]}" "${NP_ON[@]}" --set "networkPolicy.apiServer.port=$port"
done
refuse np-metrics-from 'networkPolicy.metricsFrom must be a list of NetworkPolicy peers' \
  "${CLUSTER[@]}" "${NP_ON[@]}" --set networkPolicy.metricsFrom=any
refuse np-not-a-map 'networkPolicy must be a map with enabled, apiServer and metricsFrom' \
  "${CLUSTER[@]}" --set networkPolicy=on
refuse np-api-not-a-map 'networkPolicy.apiServer must be a map with cidrs and port' \
  "${CLUSTER[@]}" --set networkPolicy.apiServer=on

# The values copied as they are must have the right kind.
for key in podAnnotations podLabels nodeSelector affinity resources; do
  refuse "$key-not-a-map" "$key must be a map" "${CLUSTER[@]}" --set "$key=a"
done
for key in tolerations imagePullSecrets; do
  refuse "$key-not-a-list" "$key must be a list" "${CLUSTER[@]}" --set "$key=a"
done

# Values left out or null take their defaults, with no nil-pointer error.
since=$FAILURES
for value in remediations remediations.days gitops gitops.extraMarkers networkPolicy \
  networkPolicy.apiServer serviceAccount replicaCount; do
  render "$WORK/null" "${CLUSTER[@]}" --set "$value=null" ||
    fail "$value=null does not render: $(cat "$WORK/null.err")"
  cmp -s "$WORK/null" "$WORK/default" || fail "$value=null renders unlike the default"
done
passed "$since" "null values take their defaults"
# But resources: its default is not empty, and null is refused rather than rendered as null.
RESOURCES_NULL="resources is null, which would render a container with no requests or limits:"
RESOURCES_NULL+=" set resources.requests or resources.limits to null to drop one"
refuse resources-null "$RESOURCES_NULL" "${CLUSTER[@]}" --set resources=null
printf 'resources: null\n' >"$WORK/resources-null.yaml"
refuse resources-null-from-file "$RESOURCES_NULL" "${CLUSTER[@]}" -f "$WORK/resources-null.yaml"
# Dropping both, as the message says, renders no requests and no limits.
one_field resources-dropped '.[] | select(.kind == "Deployment")
  | .spec.template.spec.containers[0].resources' '{}' --set resources.requests=null \
  --set resources.limits=null

# The arguments of every configuration rendered above, which tests/chart.rs parses with kurita's
# own parser: tests/chart/args.json must hold exactly them. KURITA_UPDATE_GOLDEN=1 rewrites it.
since=$FAILURES
ARGS_FILE="$ROOT/tests/chart/args.json"
for json in "$WORK"/render-*.json "$WORK"/field-*.json; do
  name=${json##*/}
  jq -c --arg name "${name%.json}" '.[] | select(.kind == "Deployment") | {($name):
    {deployment: .metadata.name, args: .spec.template.spec.containers[0].args}}' "$json"
done | jq -s -S add >"$WORK/args.json"
if [ "${KURITA_UPDATE_GOLDEN:-}" = 1 ]; then cp "$WORK/args.json" "$ARGS_FILE"; fi
cmp -s "$WORK/args.json" "$ARGS_FILE" || fail "tests/chart/args.json differs from the rendered \
arguments: run KURITA_UPDATE_GOLDEN=1 tests/chart/render.sh and read the diff"
passed "$since" "tests/chart/args.json holds the arguments of every render above"

if [ "$FAILURES" -ne 0 ]; then
  echo "FAIL: $FAILURES chart checks failed" >&2
  exit 1
fi
echo "ok: every chart check passed"
