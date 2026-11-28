{{- define "kurita.name" -}}
{{- .Chart.Name | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/* Cut at 55, not 63: the metrics Service is <full name>-metrics, and a Service's name is a DNS
label of at most 63 characters. The other suffixed names (-leader, -remediation-reader) name
objects whose limit is 253. */}}
{{- define "kurita.fullname" -}}
{{- if contains .Chart.Name .Release.Name }}
{{- .Release.Name | trunc 55 | trimSuffix "-" }}
{{- else }}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 55 | trimSuffix "-" }}
{{- end }}
{{- end }}

{{- define "kurita.selectorLabels" -}}
app.kubernetes.io/name: {{ include "kurita.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "kurita.labels" -}}
{{ include "kurita.selectorLabels" . }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" }}
{{- end }}

{{/* Helm renders serviceaccount.yaml before rbac.yaml, which runs kurita.validate: a
serviceAccount that is not a map is read as an empty one here, so that the refusal is
kurita.validate's message and not a template error. */}}
{{- define "kurita.serviceAccountName" -}}
{{- $sa := .Values.serviceAccount | default dict }}
{{- if not (kindIs "map" $sa) }}{{ $sa = dict }}{{ end }}
{{- default (include "kurita.fullname" .) $sa.name | toString }}
{{- end }}

{{/* replicaCount as a string, 1 when missing (--set replicaCount=null); kurita.validate allows
only 1 and 2. hasKey, not default, which would turn a 0 into 1. A number from a values file is a
float64: toString of 2.0 is 2. */}}
{{- define "kurita.replicas" -}}
{{- if and (hasKey .Values "replicaCount") (not (kindIs "invalid" .Values.replicaCount)) }}{{ .Values.replicaCount | toString }}{{ else }}1{{ end }}
{{- end }}

{{/* The Lease the replicas elect their leader with, installed with one replica too
(docs/adr/0006-security-model-and-action-catalog.md point 10). */}}
{{- define "kurita.leaderLease" -}}
{{- printf "%s-leader" (include "kurita.fullname" .) }}
{{- end }}

{{- define "kurita.image" -}}
{{- $image := .Values.image | default dict }}
{{- if $image.digest }}
{{- printf "%s@%s" (toString $image.repository) (toString $image.digest) }}
{{- else }}
{{- printf "%s:%s" (toString $image.repository) (toString (default .Chart.AppVersion $image.tag)) }}
{{- end }}
{{- end }}

{{/* remediations.days as a string, 7 when missing or null; kurita.validate allows 1-65535. A
number from a values file is a float64: toString of 7.0 is 7. */}}
{{- define "kurita.remediationDays" -}}
{{- $r := .Values.remediations | default dict }}
{{- if and (kindIs "map" $r) (hasKey $r "days") (not (kindIs "invalid" $r.days)) }}{{ toString $r.days }}{{ else }}7{{ end }}
{{- end }}

{{/*
The rules of the ClusterRole (rbac.scope=cluster) and of every Role (rbac.scope=namespaced): the
permissions of docs/adr/0006-security-model-and-action-catalog.md point 11 and
docs/adr/0008-contract-with-kausa.md point 7, as listed in docs/reference/helm-chart.md, and
nothing else. No value changes them. On Pods only get: nothing in v0.1 lists them (0006, Update
2026-11-28). A later feature adds its rules only here, so that both scopes grant the same. The
Lease's rule is not here: it is in leader-election.yaml.
*/}}
{{- define "kurita.rules" -}}
- apiGroups: [""]
  resources: ["pods"]
  verbs: ["get"]
- apiGroups: ["apps"]
  resources: ["deployments"]
  verbs: ["get"]
- apiGroups: ["apps"]
  resources: ["replicasets"]
  verbs: ["get", "list"]
- apiGroups: ["batch"]
  resources: ["jobs"]
  verbs: ["get"]
- apiGroups: [""]
  resources: ["persistentvolumeclaims"]
  verbs: ["get"]
- apiGroups: ["autoscaling"]
  resources: ["horizontalpodautoscalers"]
  verbs: ["get"]
- apiGroups: [""]
  resources: ["events"]
  verbs: ["create"]
- apiGroups: ["kausa.fedeam.com"]
  resources: ["incidents"]
  verbs: ["list", "watch"]
- apiGroups: ["kurita.fedeam.com"]
  resources: ["remediations"]
  verbs: ["create", "list", "delete"]
{{- end }}

{{/*
Refuses to render with a reason. rbac comes first, in this order: the scope, the list against the
scope, every name, the first repeat, and the count. Every map is read nil-safe: --set rbac=null
has no rbac map, and must reach the "not set" message, not a nil-pointer error. Then replicaCount,
remediations.days, gitops.extraMarkers (every key, the first repeat, then the count: at most 16,
the binary's bound, which no ADR sets), the image, the ServiceAccount's name, the NetworkPolicy,
and last the kind of every value that is copied into the manifests as it is.
*/}}
{{- define "kurita.validate" -}}
{{- $rbac := .Values.rbac | default dict }}
{{- if not (kindIs "map" $rbac) }}
{{- fail "rbac must be a map with scope and namespaces" }}
{{- end }}
{{- $scope := $rbac.scope | default "" | toString }}
{{- $namespaces := $rbac.namespaces | default list }}
{{- $max := 32 }}
{{- if not $scope }}
{{- fail "rbac.scope is not set: set rbac.scope=cluster to let kurita read and record in every namespace, or rbac.scope=namespaced with rbac.namespaces" }}
{{- end }}
{{- if not (has $scope (list "cluster" "namespaced")) }}
{{- fail (printf "rbac.scope must be cluster or namespaced, not '%s'" $scope) }}
{{- end }}
{{- if not (kindIs "slice" $namespaces) }}
{{- fail "rbac.namespaces must be a list of namespace names" }}
{{- end }}
{{- if and (eq $scope "namespaced") (not $namespaces) }}
{{- fail "rbac.scope=namespaced needs rbac.namespaces: the namespaces kurita may read and record in" }}
{{- end }}
{{- if and (eq $scope "cluster") $namespaces }}
{{- fail "rbac.namespaces is set but rbac.scope is cluster, which grants every namespace: set rbac.scope=namespaced" }}
{{- end }}
{{- range $namespaces }}
{{- $name := toString . }}
{{- if not (regexMatch "^[a-z0-9]([-a-z0-9]{0,61}[a-z0-9])?$" $name) }}
{{- fail (printf "rbac.namespaces: '%s' is not a namespace name (lowercase letters, digits and '-', at most 63 characters)" $name) }}
{{- end }}
{{- end }}
{{- $seen := dict }}
{{- range $namespaces }}
{{- $name := toString . }}
{{- if hasKey $seen $name }}
{{- fail (printf "rbac.namespaces: '%s' is listed twice" $name) }}
{{- end }}
{{- $_ := set $seen $name true }}
{{- end }}
{{- if gt (len $namespaces) $max }}
{{- fail (printf "rbac.namespaces lists %d namespaces; kurita watches at most %d (use rbac.scope=cluster instead)" (len $namespaces) $max) }}
{{- end }}
{{- $replicas := include "kurita.replicas" . }}
{{- if not (has $replicas (list "1" "2")) }}
{{- fail (printf "replicaCount must be 1 or 2, not '%s': a second replica is a standby that takes over through a Lease (docs/adr/0006-security-model-and-action-catalog.md point 10)" $replicas) }}
{{- end }}
{{- if not (kindIs "map" (.Values.remediations | default dict)) }}
{{- fail "remediations must be a map with days" }}
{{- end }}
{{- $days := include "kurita.remediationDays" . }}
{{- if not (regexMatch "^([1-9][0-9]{0,3}|[1-5][0-9]{4}|6[0-4][0-9]{3}|65[0-4][0-9]{2}|655[0-2][0-9]|6553[0-5])$" $days) }}
{{- fail (printf "remediations.days must be a whole number of days from 1 to 65535, not '%s'" $days) }}
{{- end }}
{{- if not (kindIs "map" (.Values.gitops | default dict)) }}
{{- fail "gitops must be a map with extraMarkers" }}
{{- end }}
{{- $g := .Values.gitops | default dict }}
{{- $markers := $g.extraMarkers | default list }}
{{- if not (kindIs "slice" $markers) }}
{{- fail "gitops.extraMarkers must be a list of label or annotation keys" }}
{{- end }}
{{- range $markers }}
{{- $key := toString . }}
{{- $prefixOk := true }}
{{- $name := $key }}
{{- if contains "/" $key }}
{{- $parts := splitn "/" 2 $key }}
{{- $prefixOk = and (le (len $parts._0) 253) (regexMatch "^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$" $parts._0) }}
{{- $name = $parts._1 }}
{{- end }}
{{- if not (and $prefixOk (regexMatch "^[A-Za-z0-9]([-A-Za-z0-9_.]{0,61}[A-Za-z0-9])?$" $name)) }}
{{- fail (printf "gitops.extraMarkers: '%s' is not a label or annotation key (an optional DNS subdomain and '/', then at most 63 letters, digits, '-', '_' and '.', starting and ending with a letter or digit)" $key) }}
{{- end }}
{{- end }}
{{- $seenMarkers := dict }}
{{- range $markers }}
{{- $key := toString . }}
{{- if hasKey $seenMarkers $key }}
{{- fail (printf "gitops.extraMarkers: '%s' is listed twice" $key) }}
{{- end }}
{{- $_ := set $seenMarkers $key true }}
{{- end }}
{{- if gt (len $markers) 16 }}
{{- fail (printf "gitops.extraMarkers lists %d keys; kurita takes at most 16 extra marker keys" (len $markers)) }}
{{- end }}
{{- $image := .Values.image | default dict }}
{{- if not (kindIs "map" $image) }}
{{- fail "image must be a map with repository, tag, digest and pullPolicy" }}
{{- end }}
{{- if not $image.repository }}
{{- fail "image.repository is required" }}
{{- end }}
{{- if and $image.digest (not (regexMatch "^sha256:[0-9a-f]{64}$" (toString $image.digest))) }}
{{- fail (printf "image.digest must be sha256: and 64 lowercase hexadecimal digits, not '%s'" (toString $image.digest)) }}
{{- end }}
{{- if not (or (kindIs "invalid" $image.tag) (kindIs "string" $image.tag)) }}
{{- fail (printf "image.tag must be a string, not '%s': quote it in a values file or pass it with --set-string, since YAML reads a tag such as 1.10 as the number 1.1" (toString $image.tag)) }}
{{- end }}
{{- if and $image.tag (not (regexMatch "^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$" (toString $image.tag))) }}
{{- fail (printf "image.tag must be an image tag (letters, digits, '_', '.' and '-', at most 128 characters), not '%s'" (toString $image.tag)) }}
{{- end }}
{{- if not (has (toString $image.pullPolicy) (list "Always" "IfNotPresent" "Never")) }}
{{- fail (printf "image.pullPolicy must be Always, IfNotPresent or Never, not '%s'" (toString $image.pullPolicy)) }}
{{- end }}
{{- $sa := .Values.serviceAccount | default dict }}
{{- if not (kindIs "map" $sa) }}
{{- fail "serviceAccount must be a map with name and annotations" }}
{{- end }}
{{- if not (or (kindIs "invalid" $sa.name) (kindIs "string" $sa.name)) }}
{{- fail (printf "serviceAccount.name must be a string, not '%s': quote it in a values file or pass it with --set-string" (toString $sa.name)) }}
{{- end }}
{{- if and $sa.name (not (regexMatch "^[a-z0-9]([-a-z0-9]*[a-z0-9])?(\\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*$" (toString $sa.name))) }}
{{- fail (printf "serviceAccount.name: '%s' is not a ServiceAccount name (lowercase letters, digits, '-' and '.')" (toString $sa.name)) }}
{{- end }}
{{- if and $sa.name (gt (len (toString $sa.name)) 253) }}
{{- fail "serviceAccount.name is longer than 253 characters" }}
{{- end }}
{{- $np := .Values.networkPolicy | default dict }}
{{- if not (kindIs "map" $np) }}
{{- fail "networkPolicy must be a map with enabled, apiServer and metricsFrom" }}
{{- end }}
{{- if not (kindIs "bool" ($np.enabled | default false)) }}
{{- fail (printf "networkPolicy.enabled must be true or false, not '%s'" (toString $np.enabled)) }}
{{- end }}
{{- $api := $np.apiServer | default dict }}
{{- if not (kindIs "map" $api) }}
{{- fail "networkPolicy.apiServer must be a map with cidrs and port" }}
{{- end }}
{{- $cidrs := $api.cidrs | default list }}
{{- if not (kindIs "slice" $cidrs) }}
{{- fail "networkPolicy.apiServer.cidrs must be a list of CIDRs" }}
{{- end }}
{{- if and $np.enabled (not $cidrs) }}
{{- fail "networkPolicy.apiServer.cidrs is required with networkPolicy.enabled: without it kurita cannot reach the API server" }}
{{- end }}
{{- /* A pattern, not a parser: IPv4 octets 0 to 255 and a prefix to 32; IPv6 hex groups, in full
or with one '::', and a prefix to 128. It does not check the host bits nor the group count
around '::', and it refuses an IPv6 address written with a dotted IPv4 tail. */}}
{{- $octet := "(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])" }}
{{- $v4 := printf "%s(\\.%s){3}/(3[0-2]|[12]?[0-9])" $octet $octet }}
{{- $groups := "([0-9a-fA-F]{1,4}:){0,6}[0-9a-fA-F]{1,4}" }}
{{- $v6 := printf "(([0-9a-fA-F]{1,4}:){7}[0-9a-fA-F]{1,4}|(%s)?::(%s)?)" $groups $groups }}
{{- $cidr := printf "^(%s|%s/(12[0-8]|1[01][0-9]|[1-9]?[0-9]))$" $v4 $v6 }}
{{- range $cidrs }}
{{- if not (regexMatch $cidr (toString .)) }}
{{- fail (printf "networkPolicy.apiServer.cidrs: '%s' is not a CIDR (an IPv4 or IPv6 address, '/' and a prefix length)" (toString .)) }}
{{- end }}
{{- end }}
{{- $port := "6443" }}
{{- if and (hasKey $api "port") (not (kindIs "invalid" $api.port)) }}{{ $port = toString $api.port }}{{ end }}
{{- if not (regexMatch "^([1-9][0-9]{0,3}|[1-5][0-9]{4}|6[0-4][0-9]{3}|65[0-4][0-9]{2}|655[0-2][0-9]|6553[0-5])$" $port) }}
{{- fail (printf "networkPolicy.apiServer.port must be a port from 1 to 65535, not '%s'" $port) }}
{{- end }}
{{- if not (kindIs "slice" ($np.metricsFrom | default list)) }}
{{- fail "networkPolicy.metricsFrom must be a list of NetworkPolicy peers" }}
{{- end }}
{{- if kindIs "invalid" .Values.resources }}
{{- fail "resources is null, which would render a container with no requests or limits: set resources.requests or resources.limits to null to drop one" }}
{{- end }}
{{- range $key := list "podAnnotations" "podLabels" "nodeSelector" "affinity" "resources" }}
{{- if not (kindIs "map" (index $.Values $key | default dict)) }}
{{- fail (printf "%s must be a map" $key) }}
{{- end }}
{{- end }}
{{- if not (kindIs "map" ($sa.annotations | default dict)) }}
{{- fail "serviceAccount.annotations must be a map" }}
{{- end }}
{{- range $key := list "tolerations" "imagePullSecrets" }}
{{- if not (kindIs "slice" (index $.Values $key | default list)) }}
{{- fail (printf "%s must be a list" $key) }}
{{- end }}
{{- end }}
{{- end }}
