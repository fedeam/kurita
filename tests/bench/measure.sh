#!/usr/bin/env bash
# The measurements of kurita in a cluster (docs/how-to/run-the-measurements.md): one mode a run,
# each the measurement of one bar of docs/adr/0008-contract-with-kausa.md or of one item that
# its "Not verified" and the reference pages leave open. kurita's image is built from this
# checkout and installed with its chart; the Incidents are hand-made, from the pinned copy of
# kausa's resource (tests/e2e/incident-crd.yaml), and the Remediations that fill the cap are made
# by the operator's client. Each run writes its numbers to its own output directory.
#
# The context comes from KURITA_BENCH_CONTEXT and nothing else: kind-kurita-bench-<name>, a kind
# cluster this script creates for the run and deletes at the end, also on failure; or, with
# --not-kind, a context of your kubeconfig, for the modes that need nothing of kind's (bar4,
# latency, replicasets-5000), where the script installs kurita in its own namespaces and removes
# everything it created at the end.
set -euo pipefail

MODES="bar4 bar8 bar9 records-2501 replicasets-5000 latency big-metadata handover"
NOT_KIND_MODES="bar4 latency replicasets-5000"

usage() {
  cat << EOF
Usage: KURITA_BENCH_CONTEXT=<context> tests/bench/measure.sh <mode> [--not-kind
       --image-repository <repository> --image-tag <tag>]

Modes, one a run:
  bar4              1,024 Incidents created in a row: kurita's relists, watch restarts and
                    leadership changes before and after, the time to handle them all, peak RSS.
  bar8              500 Incidents claimed, then a relist of kurita's watch forced from outside:
                    the creates kurita sends after it (expected 0).
  bar9              The cap filled by 500 Remediations younger than 6 hours: an Incident older
                    than 6 hours, one young Incident at the cap, then 3 records made 7 hours old
                    in etcd and a new term: the creates, Events and deletes at each step.
  records-2501      2,501 Remediations 7 hours old at a term's start: the lists, the passes,
                    their deletes and times, until kurita decides again.
  replicasets-5000  5,000 ReplicaSets in one namespace (H3): the time of kurita's list of them
                    and of each page, peak RSS; then 5,001.
  latency           One Incident at a time, five times: from the Incident's create to kurita's
                    Event.
  big-metadata      Incidents of about 1.5 MiB of metadata each, and a forced relist: peak RSS;
                    an Incident nested 65 levels deep, read back.
  handover          Two replicas: the holder paused (SIGSTOP) while it decides; the time until
                    the other takes the Lease, against the bound of 40 s; the creates the paused
                    one sends once resumed.

  KURITA_BENCH_CONTEXT  kind-kurita-bench-<name>: a kind cluster of that name is created, used
                        and deleted (the name must be free). Any other context needs
                        --not-kind; a kind context of another name is refused. No default.
  --not-kind            Run against a context that is not kind's, read from your kubeconfig,
                        which is never written: only $NOT_KIND_MODES.
                        kurita is installed with rbac.scope=namespaced over the run's
                        namespaces; its CustomResourceDefinition must not exist there.
  --image-repository, --image-tag
                        With --not-kind: kurita's image, which the cluster must be able to pull.
  -h, --help            This text.

Everything created is under the prefix kurita-bench. The output goes to
tests/bench/out/<mode>-<time>-<commit>/, which git ignores.
EOF
}

MODE=
ARG_NOT_KIND=0
IMAGE_REPOSITORY=
IMAGE_TAG=
while [ "$#" -gt 0 ]; do
  case "$1" in
    -h | --help) usage; exit 0 ;;
    --not-kind) ARG_NOT_KIND=1 ;;
    --image-repository) IMAGE_REPOSITORY=${2:?--image-repository needs a value}; shift ;;
    --image-tag) IMAGE_TAG=${2:?--image-tag needs a value}; shift ;;
    -*) usage >&2; exit 2 ;;
    *) [ -z "$MODE" ] || { usage >&2; exit 2; }; MODE=$1 ;;
  esac
  shift
done
case " $MODES " in
  *" $MODE "*) ;;
  *) echo "a mode is needed: one of $MODES" >&2; exit 2 ;;
esac

cd "$(dirname "$0")/../.."
# shellcheck source=tests/bench/lib.sh
. tests/bench/lib.sh
NOT_KIND=$ARG_NOT_KIND

# ---------------------------------------------------------------------------------------------
# The cluster, the image and the chart.

setup() {
  for tool in kubectl helm jq python3; do
    command -v "$tool" > /dev/null || fail "$tool is needed"
  done
  if [ "$NOT_KIND" = 1 ]; then
    case " $NOT_KIND_MODES " in
      *" $MODE "*) ;;
      *) fail "the mode $MODE needs kind: only $NOT_KIND_MODES run with --not-kind" ;;
    esac
  fi
  bench_context
  if [ "$KIND_MODE" = 1 ]; then
    for tool in docker kind; do command -v "$tool" > /dev/null || fail "$tool is needed"; done
    require_free_name
  else
    [ -n "$IMAGE_REPOSITORY" ] && [ -n "$IMAGE_TAG" ] ||
      fail "--not-kind needs --image-repository and --image-tag"
    IMAGE=$IMAGE_REPOSITORY:$IMAGE_TAG
    PULL_POLICY=IfNotPresent
    if k get crd "$REMEDIATIONS" > /dev/null 2>&1; then
      fail "$REMEDIATIONS exists on this cluster: the measurement installs its own"
    fi
  fi
  start_out "$MODE"
  if [ "$KIND_MODE" = 1 ]; then
    echo "Building kurita's image $IMAGE from this checkout"
    docker build --target runtime -t "$IMAGE" . > "$OUT/build.txt" 2>&1 ||
      { tail -n 30 "$OUT/build.txt" >&2; fail "the image build failed"; }
    create_cluster
    kind load docker-image --name "$CLUSTER" "$IMAGE" > /dev/null
  fi
  record_versions
  make_namespace "$SYSTEM"
  install_incident_crd
  start_sampler
}

# kurita's chart, from this checkout; $@ more helm arguments. In kind the image built above, the
# cluster scope; elsewhere the image named, the namespaced scope over the run's namespaces.
install_kurita() {
  args=(--namespace "$SYSTEM")
  if [ "$KIND_MODE" = 1 ]; then
    args+=(--set "image.repository=${IMAGE%:*}" --set "image.tag=${IMAGE##*:}"
      --set image.pullPolicy=Never --set rbac.scope=cluster)
  else
    local watched=() one
    for one in ${MADE_NAMESPACES[@]+"${MADE_NAMESPACES[@]}"}; do
      [ "$one" = "$SYSTEM" ] || watched+=("$one")
    done
    args+=(--set "image.repository=$IMAGE_REPOSITORY" --set "image.tag=$IMAGE_TAG"
      --set image.pullPolicy=IfNotPresent --set rbac.scope=namespaced
      --set "rbac.namespaces={$(IFS=,; echo "${watched[*]}")}")
  fi
  INSTALLED=1
  h install "$RELEASE" charts/kurita "${args[@]}" "$@" --wait --timeout 180s > /dev/null
  wait_for 120 term_ready || fail "kurita did not lead with its ledger and source within 120 s"
}

deployment() { k -n "$SYSTEM" get deployment -l app.kubernetes.io/name=kurita -o name; }
no_pods() { [ -z "$(k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita -o name)" ]; }
# kurita scaled to $1 replicas, and, above 0, leading again.
scale_kurita() {
  k -n "$SYSTEM" scale "$(deployment)" --replicas="$1" > /dev/null
  if [ "$1" = 0 ]; then
    wait_for 120 no_pods || fail "kurita's Pods did not go within 120 s"
  else
    wait_for 120 term_ready || fail "kurita did not lead again within 120 s"
  fi
}
# The restarts of kurita's containers, all Pods.
pod_restarts() {
  k -n "$SYSTEM" get pods -l app.kubernetes.io/name=kurita -o json |
    jq '[.items[].status.containerStatuses[]?.restartCount] | add // 0'
}

# A crash-looping Deployment web in $1, and the Incident about it in $WORK/incident-$1.json.
crash_template() {
  crashloop "$1" web web
  wait_for 150 crashlooping "$1" web || fail "the Deployment web in $1 did not crash-loop"
  incident_for "$1" web "$(new_fp)"
}

# ---------------------------------------------------------------------------------------------
# What kurita counts and what the API server saw.

# The Incidents the leader has handled: decided, ignored or skipped. One not decided (logged
# "incident not decided") is not counted here.
handled() {
  endpoint "$(holder)" metrics | awk '
    $1 ~ /^kurita_(decisions|incidents_ignored|incidents_skipped)_total/ { s += $2 }
    END { printf "%d\n", s }'
}
# Wait up to $1 seconds for handled() to reach $2. Prints the seconds from $3 to the last
# Incident handled: when it reached $2, or, when it stopped short for 60 s or at $1, the last
# change, and then writes the count reached to $WORK/handled.txt (one not decided is not counted).
wait_handled() {
  local limit=$1 target=$2 from=$3 last=-1 still=0 start n at
  start=$(date +%s)
  at=$(now)
  while :; do
    n=$(handled 2> /dev/null || echo "$last")
    if [ "$n" -ge "$target" ]; then
      echo "$n" > "$WORK/handled.txt"
      since "$(now)" "$from"
      return 0
    fi
    if [ "$n" = "$last" ]; then still=$((still + 1)); else still=0 last=$n at=$(now); fi
    if [ "$still" -ge 120 ] || [ $(($(date +%s) - start)) -ge "$limit" ]; then
      echo "kurita handled $n of $target, then nothing more" >&2
      echo "$n" > "$WORK/handled.txt"
      since "$at" "$from"
      return 0
    fi
    sleep 0.5
  done
}

# The counts of kurita's log lines by msg, as JSON.
log_counts() {
  kurita_log | jq -sc 'group_by(.msg) | map({(.[0].msg): length}) | add // {}' 2> /dev/null ||
    echo '{}'
}

# kurita's requests in the audit log, kind only, as JSON lines with t0 and t1, the times the
# request was received and completed in milliseconds, its verb, resource, namespace, name, code,
# source address, the Pod its token is bound to, and whether it is a list's later page.
requests() {
  audit_all | jq -c "$JQ_MS"'{t0: (.requestReceivedTimestamp | ms),
    t1: (.stageTimestamp | ms), verb, resource: .objectRef.resource,
    ns: .objectRef.namespace, name: .objectRef.name, code: .responseStatus.code,
    ip: (.sourceIPs[0] // ""), more: (.requestURI | test("[?&]continue=")),
    pod: (.user.extra["authentication.kubernetes.io/pod-name"][0] // "")}'
}
# The number of kurita's requests of verb $1 on resource $2.
count() { requests | jq -s --arg v "$1" --arg r "$2" \
  '[.[] | select(.verb == $v and .resource == $r)] | length'; }
# The Incident creates by anyone, kind only, as JSON lines with t0, t1 and name.
incident_creates() {
  audit_raw | jq -c "$JQ_MS"'select(.verb == "create" and .objectRef.resource == "incidents")
    | {t0: (.requestReceivedTimestamp | ms), t1: (.stageTimestamp | ms),
       name: .objectRef.name, ns: .objectRef.namespace, code: .responseStatus.code}'
}
# Milliseconds since the epoch, now.
now_ms() { python3 -I -c 'import time; print(int(time.time() * 1000))'; }

# ---------------------------------------------------------------------------------------------
# The modes.

# Bar 4, kurita's side: 1,024 Incidents created in a row by one client, each a request of its
# own, as kausa sends them; the cap stops kurita's creates at 500, so 524 are ignored at-cap.
mode_bar4() {
  ns=$PREFIX-burst
  make_namespace "$ns"
  install_kurita
  crash_template "$ns"
  incident_copies "$WORK/incident-$ns.json" 1024 "$WORK/burst.json"
  snapshot before
  r0=$(msum kurita_watch_relists_total) w0=$(msum kurita_watch_restarts_total)
  c0=$(msum kurita_leadership_changes_total) h0=$(handled) p0=$(pod_restarts)
  leader=$(holder)
  if [ "$KIND_MODE" = 1 ]; then
    l0=$(requests | jq -s '[.[] | select(.verb == "list" and .resource == "incidents"
      and (.more | not))] | length')
    x0=$(count watch incidents)
  fi
  t0=$(now)
  k create -f "$WORK/burst.json" > /dev/null
  sent=$(since "$(now)" "$t0")
  drain=$(wait_handled 900 $((h0 + 1024)) "$t0")
  sleep 10
  snapshot after
  rss_read after
  dr=$(($(msum kurita_watch_relists_total) - r0))
  dw=$(($(msum kurita_watch_restarts_total) - w0))
  dc=$(($(msum kurita_leadership_changes_total) - c0))
  dp=$(($(pod_restarts) - p0))
  result incidents 1024
  result create_seconds "$sent"
  result drain_seconds "$drain"
  result handled_delta $(($(cat "$WORK/handled.txt") - h0))
  result relists_delta "$dr"
  result watch_restarts_delta "$dw"
  result leadership_changes_delta "$dc"
  result pod_restarts_delta "$dp"
  result same_leader "$([ "$(holder)" = "$leader" ] && echo yes || echo no)"
  result creates_created "$(msum kurita_remediation_creates_total '"created"')"
  result ignored_at_cap "$(msum kurita_incidents_ignored_total '"at-cap"')"
  result log_counts "$(log_counts)"
  if [ "$KIND_MODE" = 1 ]; then
    result incident_lists_delta $(($(requests | jq -s '[.[] | select(.verb == "list"
      and .resource == "incidents" and (.more | not))] | length') - l0))
    result incident_watches_delta $(($(count watch incidents) - x0))
  fi
  result peak_rss_kib "$(rss_peak)"
  verdict=pass
  [ "$dr" = 0 ] && [ "$dw" = 0 ] && [ "$dc" = 0 ] && [ "$dp" = 0 ] || verdict=fail
  result bar4_kurita "$verdict"
}

# Bar 8: 500 Incidents decided and claimed, then a relist of kurita's watch forced from outside
# (force_relist in tests/bench/lib.sh), which delivers the 500 again.
mode_bar8() {
  ns=$PREFIX-claimed
  make_namespace "$ns"
  install_kurita
  crash_template "$ns"
  incident_copies "$WORK/incident-$ns.json" 500 "$WORK/claimed.json"
  h0=$(handled)
  t0=$(now)
  k create -f "$WORK/claimed.json" > /dev/null
  result decide_500_seconds "$(wait_handled 900 $((h0 + 500)) "$t0")"
  result handled_delta $(($(cat "$WORK/handled.txt") - h0))
  records=$(remediations_in "$ns")
  result records "$records"
  [ "$records" = 500 ] || fail "500 records were expected in $ns, not $records"
  sleep 5
  snapshot before
  r0=$(msum kurita_watch_relists_total) w0=$(msum kurita_watch_restarts_total)
  s0=$(msum kurita_incidents_skipped_total '"claimed"') c0=$(msum kurita_leadership_changes_total)
  e0=$(msum kurita_lease_errors_total) m0=$(msum kurita_remediation_creates_total)
  a0=$(count create remediations)
  leader=$(holder)
  force_relist
  cut_ms=$CUT_MS
  relisted() { [ "$(msum kurita_watch_relists_total)" -gt "$r0" ]; }
  wait_for 150 relisted || fail "kurita did not relist within 150 s of the cut"
  result relist_after_cut_seconds "$(since "$(now)" "$(python3 -I -c \
    "print($cut_ms / 1000)")")"
  claimed() { [ "$(msum kurita_incidents_skipped_total '"claimed"')" -ge $((s0 + 500)) ]; }
  wait_for 120 claimed || fail "the 500 Incidents were not skipped as claimed within 120 s"
  sleep 15
  snapshot after
  rss_read after
  creates=$(($(count create remediations) - a0))
  result creates_after_relist "$creates"
  result creates_counted_delta $(($(msum kurita_remediation_creates_total) - m0))
  result skipped_claimed_delta $(($(msum kurita_incidents_skipped_total '"claimed"') - s0))
  result relists_delta $(($(msum kurita_watch_relists_total) - r0))
  result watch_restarts_delta $(($(msum kurita_watch_restarts_total) - w0))
  result lease_errors_delta $(($(msum kurita_lease_errors_total) - e0))
  result leadership_changes_delta $(($(msum kurita_leadership_changes_total) - c0))
  result same_leader "$([ "$(holder)" = "$leader" ] && echo yes || echo no)"
  result incident_list_pages_after_cut "$(requests | jq -s --argjson t "$cut_ms" \
    '[.[] | select(.verb == "list" and .resource == "incidents" and .t0 >= $t)] | length')"
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
  result bar8 "$([ "$creates" = 0 ] && echo pass || echo fail)"
}

# Bar 9: the cap filled by 500 records of the operator's, younger than 6 hours.
mode_bar9() {
  ns=$PREFIX-cap fill=$PREFIX-fill
  make_namespace "$ns"
  make_namespace "$fill"
  install_kurita
  crash_template "$ns"
  # kurita stopped while the records are made and the old Incident is aged, so that it reads
  # them all in one list at its next term's start.
  scale_kurita 0
  remediation_list "$fill" 500 "$WORK/fill.json"
  k create -f "$WORK/fill.json" > /dev/null
  a_fp=$(new_fp)
  incident_for "$ns" web "$a_fp"
  cp "$WORK/incident-$ns.json" "$WORK/incident-a.json"
  k create -f "$WORK/incident-a.json" > /dev/null
  old=$(iso $(($(date +%s) - 7 * 3600)))
  a_name=$(jq -r .metadata.name "$WORK/incident-a.json")
  aged=$(echo "/registry/kausa.fedeam.com/incidents/$ns/$a_name" | age_keys "$old")
  [ "$aged" = 1 ] || fail "the Incident was not rewritten in etcd ($aged keys)"
  # The API server serves the rewrite once its watch of etcd has seen it.
  a_created() { k -n "$ns" get incident "$a_name" -o jsonpath='{.metadata.creationTimestamp}'; }
  a_aged() { [ "$(a_created)" = "$old" ]; }
  wait_for 15 a_aged || fail "the Incident's creationTimestamp is $(a_created), not $old"
  result aged_incident_creation "7 h before the run, written in etcd"
  scale_kurita 1
  sleep 10
  result step1_listed "$(lmetric kurita_remediations_listed)"
  result step1_too_old "$(msum kurita_incidents_ignored_total '"too-old"')"
  result step1_creates "$(count create remediations)"
  # A young Incident at the cap.
  a0=$(count create remediations) v0=$(count create events) d0=$(count delete remediations)
  incident_for "$ns" web "$(new_fp)"
  cp "$WORK/incident-$ns.json" "$WORK/incident-b.json"
  b_record=$(jq -r .metadata.name "$WORK/incident-b.json" | sed 's/^kausa\./kurita./')
  k create -f "$WORK/incident-b.json" > /dev/null
  at_cap() { [ "$(msum kurita_incidents_ignored_total '"at-cap"')" -ge 1 ]; }
  wait_for 60 at_cap || fail "the young Incident was not ignored at-cap within 60 s"
  sleep 10
  snapshot at-cap
  result step2_at_cap "$(msum kurita_incidents_ignored_total '"at-cap"')"
  result step2_creates $(($(count create remediations) - a0))
  result step2_events $(($(count create events) - v0))
  result step2_deletes $(($(count delete remediations) - d0))
  result step2_log "$(log_lines 'incident ignored' | jq -sc 'map(del(.ts))')"
  # Three records made 7 hours old, a minute apart, and a new term to read them.
  three=()
  while read -r one; do three+=("$one"); done < <(k -n "$fill" get "$REMEDIATIONS" -o name |
    head -n 3 | sed 's|.*/||')
  base=$(($(date +%s) - 7 * 3600))
  for i in 0 1 2; do
    aged=$(echo "/registry/$GROUP/remediations/$fill/${three[$i]}" |
      age_keys "$(iso $((base + 60 * i)))")
    [ "$aged" = 1 ] || fail "the record ${three[$i]} was not rewritten in etcd ($aged keys)"
  done
  result aged_records "${three[*]}"
  rss_read before-new-term
  a0=$(count create remediations) d0=$(count delete remediations)
  old_leader=$(holder)
  k -n "$SYSTEM" delete pod "$old_leader" --wait=false > /dev/null
  new_term() { [ "$(holder)" != "$old_leader" ] && term_ready; }
  wait_for 150 new_term || fail "no new term within 150 s"
  made() { k -n "$ns" get "$REMEDIATIONS" "$b_record" > /dev/null 2>&1; }
  wait_for 90 made || fail "the young Incident's record was not made within 90 s of the new term"
  sleep 10
  snapshot after
  rss_read after
  deleted=$(requests | jq -sr --argjson n "$d0" '[.[] | select(.verb == "delete"
    and .resource == "remediations")][$n:] | map("\(.name):\(.code)") | join(" ")')
  creates=$(($(count create remediations) - a0))
  result step3_deleted "$deleted"
  result step3_creates "$creates"
  result step3_too_old "$(msum kurita_incidents_ignored_total '"too-old"')"
  result step3_listed "$(lmetric kurita_remediations_listed)"
  result step3_young_record "$b_record"
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
  young_deleted=no
  for name in $deleted; do
    case " ${three[*]} " in *" ${name%%:*} "*) ;; *) young_deleted=yes ;; esac
  done
  verdict=pass
  [ "$(grep -c . <<< "${deleted// /$'\n'}")" = 1 ] && [ "${deleted%%:*}" = "${three[0]}" ] &&
    [ "$young_deleted" = no ] && [ "$creates" = 1 ] || verdict=fail
  grep -q '^step2_creates=0$' "$OUT/results.txt" &&
    grep -q '^step2_events=0$' "$OUT/results.txt" &&
    grep -q '^step2_deletes=0$' "$OUT/results.txt" &&
    grep -q '^step1_creates=0$' "$OUT/results.txt" || verdict=fail
  result bar9 "$verdict"
}

# 2,501 Remediations 7 hours old when a term starts: expected, 2 passes of 500 deletes with no
# ledger (2,501 to 2,001 to 1,501), then a ledger whose sweep brings the records to 499.
mode_records_2501() {
  ns=$PREFIX-rec fill=$PREFIX-fill
  make_namespace "$ns"
  make_namespace "$fill"
  install_kurita
  crash_template "$ns"
  scale_kurita 0
  for i in 1 2 3 4 5; do
    remediation_list "$fill" 500 "$WORK/fill-$i.json"
    k create -f "$WORK/fill-$i.json" > /dev/null
  done
  remediation_list "$fill" 1 "$WORK/fill-6.json"
  k create -f "$WORK/fill-6.json" > /dev/null
  n=$(k -n "$fill" get "$REMEDIATIONS" -o name | wc -l | tr -d ' ')
  result records_made "$n"
  [ "$n" = 2501 ] || fail "2501 records were expected, not $n"
  aged=$(etcd_keys "/registry/$GROUP/remediations/$fill/" |
    age_keys "$(iso $(($(date +%s) - 7 * 3600)))")
  result records_aged "$aged"
  [ "$aged" = 2501 ] || fail "2501 records were to be rewritten in etcd, not $aged"
  k create -f "$WORK/incident-$ns.json" > /dev/null
  record=$(record_name "$ns")
  start_ms=$(now_ms)
  k -n "$SYSTEM" scale "$(deployment)" --replicas=1 > /dev/null
  ledger_ms=
  for _ in $(seq 1 900); do
    if [ -z "$ledger_ms" ] && [ "$(lmetric kurita_ledger_ready 2> /dev/null)" = 1 ]; then
      ledger_ms=$(now_ms)
    fi
    k -n "$ns" get "$REMEDIATIONS" "$record" > /dev/null 2>&1 && break
    sleep 1
  done
  k -n "$ns" get "$REMEDIATIONS" "$record" > /dev/null 2>&1 ||
    fail "kurita did not decide the Incident within 900 s of its start"
  sleep 10
  snapshot after
  rss_read after
  requests | jq -c --argjson t "$start_ms" 'select(.t0 >= $t and .resource == "remediations")' \
    > "$WORK/rem.jsonl"
  # Each list: its pages, from its first request to its last answer; the deletes after it.
  jq -sc '
    reduce .[] as $r ({lists: [], cur: null};
      if $r.verb == "list" and ($r.more | not) then
        .lists += [{start: $r.t0, end: $r.t1, pages: 1, deletes: 0, creates: 0}]
      elif $r.verb == "list" then
        .lists[-1].pages += 1 | .lists[-1].end = $r.t1
      elif $r.verb == "delete" then .lists[-1].deletes += 1
      elif $r.verb == "create" then .lists[-1].creates += 1
      else . end)
    | .lists | map({pages, seconds: ((.end - .start) / 1000), deletes, creates})' \
    "$WORK/rem.jsonl" > "$OUT/lists.json"
  result lists "$(cat "$OUT/lists.json")"
  first_ms=$(jq -s '[.[] | select(.verb == "list")][0].t0' "$WORK/rem.jsonl")
  made_ms=$(jq -s '[.[] | select(.verb == "create")][0].t1' "$WORK/rem.jsonl")
  result first_list_after_scale_seconds "$(python3 -I -c "print(($first_ms - $start_ms) / 1000)")"
  if [ -n "$ledger_ms" ]; then
    result ledger_ready_seen_after_first_list_seconds \
      "$(python3 -I -c "print(round(($ledger_ms - $first_ms) / 1000))")"
  fi
  result decided_after_first_list_seconds "$(python3 -I -c "print(($made_ms - $first_ms) / 1000)")"
  result records_left "$(k get "$REMEDIATIONS" -A -o name | wc -l | tr -d ' ')"
  result deleted_counted "$(msum kurita_remediations_deleted_total)"
  result deleted_by_reason "$(endpoint "$(holder)" metrics |
    grep '^kurita_remediations_deleted_total' | tr '\n' ' ')"
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
  passes=$(jq '[.[] | select(.deletes > 0)] | length' "$OUT/lists.json")
  nolist=$(jq '[.[:-1][] | select(.deletes == 500)] | length' "$OUT/lists.json")
  result passes_without_ledger "$nolist"
  result lists_with_deletes "$passes"
  result expected_2_passes "$([ "$nolist" = 2 ] && echo pass || echo fail)"
}

# H3: 5,000 ReplicaSets in one namespace, kurita's whole list of them in pages of 10 (at most
# 500 pages), for one Incident about a Deployment there; then 5,001.
mode_replicasets_5000() {
  ns=$PREFIX-rs
  make_namespace "$ns"
  install_kurita
  crash_template "$ns"
  python3 -I - "$ns" "$WORK" << 'EOF'
import json, sys
ns, work = sys.argv[1], sys.argv[2]
for chunk in range(10):
    items = []
    for i in range(chunk * 500, min(chunk * 500 + 500, 4999)):
        name = "filler-%04d" % i
        items.append({"apiVersion": "apps/v1", "kind": "ReplicaSet",
                      "metadata": {"name": name, "namespace": ns},
                      "spec": {"replicas": 0, "selector": {"matchLabels": {"filler": name}},
                               "template": {"metadata": {"labels": {"filler": name}},
                                            "spec": {"containers": [
                                                {"name": "c", "image": "none.invalid/none:0"}]}}}})
    with open("%s/rs-%d.json" % (work, chunk), "w") as f:
        json.dump({"apiVersion": "v1", "kind": "List", "items": items}, f)
EOF
  t0=$(now)
  pids=()
  for chunk in 0 1 2 3 4 5 6 7 8 9; do
    k create -f "$WORK/rs-$chunk.json" > /dev/null &
    pids+=($!)
  done
  for pid in "${pids[@]}"; do wait "$pid" || fail "a create of ReplicaSets failed"; done
  n=$(k -n "$ns" get rs -o name | wc -l | tr -d ' ')
  result replicasets "$n"
  result replicasets_create_seconds "$(since "$(now)" "$t0")"
  [ "$n" = 5000 ] || fail "5000 ReplicaSets were expected in $ns, not $n"
  one_incident() { # $1 the case: decides one Incident and prints its record's action and reason
    incident_for "$ns" web "$(new_fp)"
    rec=$(record_name "$ns")
    from_ms=$(now_ms)
    t=$(now)
    k create -f "$WORK/incident-$ns.json" > /dev/null
    made() { k -n "$ns" get "$REMEDIATIONS" "$rec" > /dev/null 2>&1; }
    wait_for 120 made || fail "no record for the Incident ($1) within 120 s"
    result "$1_record_seconds_client" "$(since "$(now)" "$t")"
    result "$1_record" "$(k -n "$ns" get "$REMEDIATIONS" "$rec" -o json |
      jq -c '.spec | {action, reason}')"
    if [ "$KIND_MODE" = 1 ]; then
      sleep 2
      requests | jq -sc --argjson t "$from_ms" '[.[] | select(.t0 >= $t and .verb == "list"
        and .resource == "replicasets")] | {pages: length,
        seconds: (if length > 0 then ((max_by(.t1).t1 - min_by(.t0).t0) / 1000) else 0 end),
        page_ms: (map(.t1 - .t0) | sort | {median: (.[length / 2 | floor] // 0),
          max: (max // 0)})}' > "$WORK/rs-list.json"
      result "$1_list" "$(cat "$WORK/rs-list.json")"
    fi
  }
  one_incident at5000
  rss_read at5000
  if [ "$KIND_MODE" = 1 ]; then
    max_ms=$(jq '.page_ms.max' "$WORK/rs-list.json")
    result h3_page_under_60ms "$(python3 -I -c "print('pass' if $max_ms < 60 else 'fail')")"
  fi
  k -n "$ns" create -f - > /dev/null << EOF
{"apiVersion": "apps/v1", "kind": "ReplicaSet", "metadata": {"name": "filler-5000"},
 "spec": {"replicas": 0, "selector": {"matchLabels": {"filler": "filler-5000"}},
  "template": {"metadata": {"labels": {"filler": "filler-5000"}},
   "spec": {"containers": [{"name": "c", "image": "none.invalid/none:0"}]}}}}
EOF
  one_incident at5001
  rss_read after
  snapshot after
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
  [ "$KIND_MODE" = 1 ] || result peak_rss_sampled_bytes "$(cat "$OUT/rss-sampled.txt" \
    2> /dev/null || echo 0)"
}

# Decision latency: one Incident at a time, five times, from the Incident's create received by
# the API server to kurita's Event create completed (kind's audit log); with --not-kind, from the
# client's create to the Event seen by polling every 0.2 s.
mode_latency() {
  ns=$PREFIX-latency
  make_namespace "$ns"
  install_kurita
  crashloop "$ns" web web
  : > "$WORK/latency.txt"
  for i in 1 2 3 4 5; do
    wait_for 150 crashlooping "$ns" web || fail "the Deployment web did not crash-loop"
    incident_for "$ns" web "$(new_fp)"
    inc=$(incident_name "$ns")
    rec=$(record_name "$ns")
    t=$(now)
    k create -f "$WORK/incident-$ns.json" > /dev/null
    seen_event=
    for _ in $(seq 1 300); do
      if k -n "$ns" get event "$rec.proposed" > /dev/null 2>&1; then
        seen_event=$(since "$(now)" "$t")
        break
      fi
      sleep 0.2
    done
    [ -n "$seen_event" ] || fail "no Event for the Incident $i within 60 s"
    echo "$i $inc $rec $seen_event" >> "$WORK/latency.txt"
    sleep 3
  done
  cp "$WORK/latency.txt" "$OUT/latency-client.txt"
  result client_seconds "$(awk '{print $4}' "$WORK/latency.txt" | tr '\n' ' ')"
  result record_action "$(k -n "$ns" get "$REMEDIATIONS" -o json |
    jq -c '[.items[].spec.action] | unique')"
  if [ "$KIND_MODE" = 1 ]; then
    incident_creates > "$WORK/inc.jsonl"
    requests > "$WORK/req.jsonl"
    : > "$WORK/lat.txt"
    while read -r _ inc rec _; do
      in_ms=$(jq -s --arg n "$inc" '[.[] | select(.name == $n)][0].t0' "$WORK/inc.jsonl")
      ev_ms=$(jq -s --arg n "$rec.proposed" '[.[] | select(.verb == "create"
        and .resource == "events" and .name == $n)][0].t1' "$WORK/req.jsonl")
      rc_ms=$(jq -s --arg n "$rec" '[.[] | select(.verb == "create"
        and .resource == "remediations" and .name == $n)][0].t1' "$WORK/req.jsonl")
      [ "$in_ms" != null ] && [ "$ev_ms" != null ] ||
        fail "the audit log lacks the Incident's create or the Event's for $inc"
      echo "$((${ev_ms%.*} - ${in_ms%.*})) $((${rc_ms%.*} - ${in_ms%.*}))" >> "$WORK/lat.txt"
    done < "$WORK/latency.txt"
    cp "$WORK/lat.txt" "$OUT/latency-audit.txt"
    result event_ms "$(awk '{print $1}' "$WORK/lat.txt" | tr '\n' ' ')"
    result record_ms "$(awk '{print $2}' "$WORK/lat.txt" | tr '\n' ' ')"
    result event_ms_median "$(awk '{print $1}' "$WORK/lat.txt" | sort -n | sed -n 3p)"
    result event_ms_max "$(awk '{print $1}' "$WORK/lat.txt" | sort -n | tail -n 1)"
    # A record and its Event as kurita wrote them: served and stored sizes.
    rec=$(awk 'NR == 1 {print $3}' "$WORK/latency.txt")
    result kurita_record_served_bytes "$(k get --raw "$V1/namespaces/$ns/remediations/$rec" |
      wc -c | tr -d ' ')"
    result kurita_record_etcd_bytes "$(etcd_bytes "/registry/$GROUP/remediations/$ns/$rec")"
    # kubectl leaves managedFields out of its output unless asked to keep them.
    result kurita_record_managers "$(k -n "$ns" get "$REMEDIATIONS" "$rec" -o json \
      --show-managed-fields | jq -c '[.metadata.managedFields[].manager]')"
  fi
  snapshot after
  rss_read after
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
}

# The memory of a relist of Incidents of about 1.5 MiB each; then an Incident nested 65 levels
# deep in metadata.managedFields[0].fieldsV1, created and read back.
mode_big_metadata() {
  ns=$PREFIX-big
  make_namespace "$ns"
  crash_template "$ns"
  base=$WORK/incident-$ns.json
  first=$(jq -r .metadata.name "$base" | sed 's/.*\.//')
  # An Incident of the template with $1 long labels and a new fingerprint, its name to match, in
  # $WORK/big-fp.json.
  big_incident() {
    local fp
    fp=$(new_fp)
    big_body "$base" "kausa.$fp.$first" "$1"
    jq --arg fp "$fp" '.spec.fingerprint = $fp' "$WORK/big.json" > "$WORK/big-fp.json"
  }
  # The most labels an Incident takes, found before kurita runs: each try is created and deleted.
  try() {
    big_incident "$1"
    if k create -f "$WORK/big-fp.json" > /dev/null 2> "$WORK/try.err"; then
      k -n "$ns" delete incident "$(jq -r .metadata.name "$WORK/big-fp.json")" > /dev/null
      return 0
    fi
    return 1
  }
  lo=0 hi=12000
  try "$hi" && fail "an Incident with $hi labels must be too large"
  try 0 || fail "an Incident of the template must be taken: $(head -c 300 "$WORK/try.err")"
  while [ $((hi - lo)) -gt 25 ]; do
    mid=$(((lo + hi) / 2))
    if try "$mid"; then lo=$mid; else hi=$mid; fi
  done
  result labels_accepted "$lo"
  result labels_refused_answer "$(try "$hi" || tr -d '\n' < "$WORK/try.err" |
    sed 's/^.*Error from server[^:]*: //' | head -c 200)"
  install_kurita
  rss_read before
  h0=$(handled)
  for _ in $(seq 1 12); do
    big_incident "$lo"
    k create -f "$WORK/big-fp.json" > /dev/null
  done
  one=$(k -n "$ns" get incidents -o name | head -n 1)
  result incident_served_bytes "$(k get --raw \
    "/apis/kausa.fedeam.com/v1alpha1/namespaces/$ns/incidents/${one#*/}" | wc -c | tr -d ' ')"
  result incident_etcd_bytes "$(etcd_bytes "/registry/kausa.fedeam.com/incidents/$ns/${one#*/}")"
  wait_handled 300 $((h0 + 12)) "$(now)" > /dev/null
  rss_read after-create
  r0=$(msum kurita_watch_relists_total) h1=$(handled)
  force_relist
  cut_ms=$CUT_MS
  relisted() { [ "$(msum kurita_watch_relists_total)" -gt "$r0" ]; }
  wait_for 150 relisted || fail "kurita did not relist within 150 s of the cut"
  wait_handled 300 $((h1 + 12)) "$(now)" > /dev/null
  sleep 5
  rss_read after-relist
  result incident_list_pages_after_cut "$(requests | jq -s --argjson t "$cut_ms" \
    '[.[] | select(.verb == "list" and .resource == "incidents" and .t0 >= $t)] | length')"
  result ignored_too_large "$(msum kurita_incidents_ignored_total '"too-large"')"
  result decisions "$(msum kurita_decisions_total)"
  # The depth: a chain of 65 objects in fieldsV1, each {"f:a": ...}.
  t0=$(msum kurita_incidents_ignored_total '"too-large"')
  incident_for "$ns" web "$(new_fp)"
  python3 -I - "$WORK/incident-$ns.json" > "$WORK/deep.json" << 'EOF'
import json, sys
obj = json.load(open(sys.argv[1]))
leaf = {}
for _ in range(64):
    leaf = {"f:a": leaf}
obj["metadata"]["managedFields"] = [{
    "manager": "bench", "operation": "Update", "apiVersion": "kausa.fedeam.com/v1alpha1",
    "fieldsType": "FieldsV1", "fieldsV1": leaf}]
print(json.dumps(obj))
EOF
  deep=$(jq -r .metadata.name "$WORK/deep.json")
  set +e
  answer=$(k create -f "$WORK/deep.json" 2>&1)
  code=$?
  set -e
  result deep_create_exit "$code"
  [ "$code" = 0 ] || result deep_create_answer "$(printf '%s' "$answer" | tr -d '\n' |
    sed 's/^.*Error from server[^:]*: //' | head -c 200)"
  depth() { python3 -I -c '
import json, sys
def d(v):
    if isinstance(v, dict): return 1 + max([d(x) for x in v.values()] or [0])
    if isinstance(v, list): return 1 + max([d(x) for x in v] or [0])
    return 0
obj = json.load(sys.stdin)
fields = [m.get("fieldsV1") for m in obj["metadata"].get("managedFields", [])]
print("object", d(obj), "fieldsV1", [d(f) for f in fields if f is not None])'; }
  result deep_sent_depth "$(depth < "$WORK/deep.json")"
  if [ "$code" = 0 ]; then
    # kubectl leaves managedFields out of its output unless asked to keep them.
    result deep_read_back_depth "$(k -n "$ns" get incident "$deep" -o json \
      --show-managed-fields | depth)"
    sleep 20
    result deep_too_large_delta $(($(msum kurita_incidents_ignored_total '"too-large"') - t0))
    result deep_record "$(k -n "$ns" get "$REMEDIATIONS" "${deep/#kausa./kurita.}" -o json \
      2> /dev/null | jq -c '.spec | {action, reason}' || echo none)"
  fi
  snapshot after
  rss_read after
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
}

# A handover: two replicas, the holder paused with SIGSTOP while it decides 30 Incidents.
mode_handover() {
  ns=$PREFIX-handover
  make_namespace "$ns"
  install_kurita --set replicaCount=2
  ready2() { [ "$(kurita_pods | wc -w | tr -d ' ')" = 2 ]; }
  wait_for 120 ready2 || fail "two replicas were not running within 120 s"
  crash_template "$ns"
  incident_copies "$WORK/incident-$ns.json" 30 "$WORK/thirty.json"
  old=$(holder)
  old_pid=$(kurita_pid "$old")
  p0=$(pod_restarts)
  from_ms=$(now_ms)
  k create -f "$WORK/thirty.json" > /dev/null
  first_create() { [ "$(requests | jq -s --argjson t "$from_ms" '[.[] | select(.t0 >= $t
    and .verb == "create" and .resource == "remediations")] | length')" -ge 1 ]; }
  wait_for 60 first_create || fail "the holder sent no create within 60 s"
  rss_read before-pause
  node=$CLUSTER-control-plane
  docker exec "$node" kill -STOP "$old_pid"
  stop_ms=$(now_ms)
  # The kubelet's liveness probe (every 20 s, 3 failures) restarts a paused container after
  # about 60 s: it is resumed by 50 s whatever happened.
  taken_ms=
  listed_ms=
  while [ $(($(now_ms) - stop_ms)) -lt 50000 ]; do
    if [ -z "$taken_ms" ]; then
      h=$(holder)
      [ -n "$h" ] && [ "$h" != "$old" ] && taken_ms=$(now_ms) new=$h
    fi
    if [ -n "$taken_ms" ] && [ -z "$listed_ms" ]; then
      listed_ms=$(requests | jq -s --argjson t "$stop_ms" --arg p "$new" '[.[]
        | select(.t0 >= $t and .verb == "list" and .resource == "remediations"
          and .pod == $p and (.more | not))][0].t1 // empty')
      [ -n "$listed_ms" ] && break
    fi
    sleep 0.5
  done
  docker exec "$node" kill -CONT "$old_pid"
  cont_ms=$(now_ms)
  [ -n "$taken_ms" ] || fail "the other replica did not take the Lease within 50 s"
  result takeover_seconds "$(python3 -I -c "print(($taken_ms - $stop_ms) / 1000)")"
  result paused_seconds "$(python3 -I -c "print(($cont_ms - $stop_ms) / 1000)")"
  [ -n "$listed_ms" ] || fail "the new holder did not list the Remediations before the resume"
  result new_holder_listed_after_pause_seconds \
    "$(python3 -I -c "print(($listed_ms - $stop_ms) / 1000)")"
  sleep 25
  requests > "$WORK/req.jsonl"
  after=$(jq -s --argjson t "$listed_ms" --arg p "$old" '[.[] | select(.pod == $p
    and .verb == "create" and .resource == "remediations" and .t1 >= $t)] | length' \
    "$WORK/req.jsonl")
  sent_after=$(jq -s --argjson t "$listed_ms" --arg p "$old" '[.[] | select(.pod == $p
    and .verb == "create" and .resource == "remediations" and .t0 >= $t)] | length' \
    "$WORK/req.jsonl")
  result old_holder_creates_completed_after_list "$after"
  result old_holder_creates_sent_after_list "$sent_after"
  result creates_409 "$(jq -s '[.[] | select(.verb == "create" and .resource == "remediations"
    and .code == 409)] | length' "$WORK/req.jsonl")"
  result creates_by_old "$(jq -s --arg p "$old" '[.[] | select(.pod == $p
    and .verb == "create" and .resource == "remediations")] | length' "$WORK/req.jsonl")"
  result creates_total "$(jq -s '[.[] | select(.verb == "create"
    and .resource == "remediations")] | length' "$WORK/req.jsonl")"
  result records "$(remediations_in "$ns")"
  result pod_restarts_delta $(($(pod_restarts) - p0))
  rss_read after
  result log_counts "$(log_counts)"
  result peak_rss_kib "$(rss_peak)"
  verdict=pass
  python3 -I -c "import sys; sys.exit(0 if ($taken_ms - $stop_ms) <= 40000 else 1)" ||
    verdict=fail
  result takeover_within_40s "$verdict"
  result old_holder_at_most_one "$([ "$after" -le 1 ] && echo pass || echo fail)"
}

setup
case "$MODE" in
  bar4) mode_bar4 ;;
  bar8) mode_bar8 ;;
  bar9) mode_bar9 ;;
  records-2501) mode_records_2501 ;;
  replicasets-5000) mode_replicasets_5000 ;;
  latency) mode_latency ;;
  big-metadata) mode_big_metadata ;;
  handover) mode_handover ;;
esac
echo "Done: the output is in $OUT"
