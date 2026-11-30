# 2026-11-30 — The measurement harness

## Request: measure kurita for 0008's bars

Write the scripts that measure kurita for the bars of
[0008](../adr/0008-contract-with-kausa.md) that are its own (4 on kurita's side, 6, 7, 8 and 9)
and for the items its "Not verified" and [Live reads](../reference/live-reads.md) leave open; run
in kind the modes that can run there, and write the rest so that they take a named context. No
change to `src/`, to the chart's templates or values, or to any bar; a failing bar is reported,
not moved.

## What was done

- **`tests/bench/lib.sh`:** the helpers over `tests/e2e/lib.sh`: the context from
  `KURITA_BENCH_CONTEXT` only, with no default, and a kind context refused unless its cluster is
  `kurita-bench-*`; the output directory with the commit, the date and the versions; the
  cleanup on exit and on failure; the peak memory from the node's `/proc/<pid>/status` in kind,
  or from the kubelet's summary elsewhere; the audit log; aging an object by rewriting its
  `creationTimestamp` in etcd; and a forced relist that resets the leader's packets to the API
  server's service address from 4 s before its watch of Incidents ends until 9 s after.
- **`tests/bench/measure-crd.sh`:** bars 6 and 7.
- **`tests/bench/measure.sh`:** one mode for each of bars 4, 8 and 9 and for the open items, each
  printing `RESULT:` lines with its pass or fail against 0008's text.
- **`tests/bench/audit-policy.yaml`:** metadata only, for kurita's requests and for the creates
  of Incidents.
- **`tests/e2e/lib.sh`:** the cluster and workload helpers moved there from `run.sh` so the bench
  can share them; the crash loop's pull policy from a constant; its empty objects built in a way
  that macOS's bash 3.2 keeps intact.
- **Docs:** [Run the measurements](../how-to/run-the-measurements.md), [Measurement of v0.1 in
  kind](../research/2026-11-30-v0.1-measurement.md), `CHANGELOG.md` and this page.

## What ran

- `measure-crd.sh`, once in kind: the Remediation resource accepted with its 16 CEL rules on
  v1.36.4, and the largest record 3,098 bytes served, 3,074 in etcd. Neither is the bar as 0008
  states it (k3s).
- `measure.sh bar4`, three times, none to the end: a bug in the crash loop's empty objects under
  bash 3.2 (fixed), kind's control plane not ready within 3 minutes, then no space left on
  Docker's disk. The disk stayed full for the rest of the day, from images and build cache of
  other projects that the run could not remove, so no other mode was started.
- Later that day, with space freed on Docker's disk, every mode once in kind at commit
  `1584c2a`, each in a cluster of its own. `measure-crd.sh` gave the same numbers again.
  `bar4` (kurita's side), `replicasets-5000`, `latency` and `handover` completed: no relist or
  restart in 1,024 Incidents, 500 pages of ReplicaSets at a median of 0.40 ms each, kurita's
  Event 11 ms after an Incident at the median, and a takeover in 39.23 s with no create from the
  paused holder after the new holder's list. The numbers and their caveats are in the research
  note.
- Four modes failed on bugs in the scripts:
  - `bar9` and `records-2501`: the script that ages objects in etcd read the input the keys were
    piped on, so no key was aged. `records-2501` ended on `SIGPIPE`. Fixed: the script goes to
    the node as an argument, and the count of aged keys is checked.
  - `bar8` and `big-metadata`: kurita never relisted. `ss -K` closes nothing on Docker Desktop's
    kernel, built without `CONFIG_INET_DIAG_DESTROY`, and an idle watch sends no packet for the
    rule to reset. Fixed: the cut is timed on the watch's own end, from its `timeoutSeconds` in
    the audit log.

- The four again in kind at commit `1c20550`, with both fixes, all completed. Bar 8 passes: no
  create after the relist, every Incident skipped as `claimed`. Bar 9 passes: at the cap no
  create and no delete for a young Incident, an Incident 7 hours old skipped, and once a record
  was 7 hours old one delete and one create. The 2,501 records took the 2 passes 0008 expects,
  and kurita decided 122.8 s after its first list. Incidents of 1.5 MiB took kurita's peak
  memory to 8,312 KiB, and the relist did not raise it. In `bar8` and `big-metadata` the cut
  also took two renewals of the Lease, a gap of 15 s, under the 20 s `RENEW_DEADLINE`.
- `big-metadata`'s read-back of the Incident nested 65 levels deep showed nothing: `kubectl get
  -o json` leaves `managedFields` out unless given `--show-managed-fields`. Fixed in `1839904`,
  and run again in kind at `f8521f9`: the server served the entry back 65 deep, beside a second
  entry 5 deep that the request did not send and the run does not explain. kurita counted one
  `too-large`, likely the deep one; its log line names no Incident. Peak memory 8,408 KiB in that
  run, 8,312 KiB at `1c20550`.

## Where the task and 0008 differ

0008 wins where they differ:

- **Bar 4** in 0008 is kausa's and kurita's together. The script measures kurita's side only;
  kausa's needs kausa.
- **Bars 6 and 7** are set on k3s, bar 7 on the oldest supported version. A kind run on v1.36.4
  is reported as kind's, and not as the bar.
- **Bar 9** in 0008 also asks that no record younger than 6 hours be deleted. The script checks
  it beside the creates and Events the task names.

## Follow-ups

- `latency`'s `kurita_record_managers` reads the record with the same `kubectl get -o json` and
  printed an empty value; it needs `--show-managed-fields` too. No doc cites it.
- A run of `bar8` or `big-metadata` whose 13 s cut takes three renewals of the Lease comes to a
  gap of about 20 s, the `RENEW_DEADLINE` (computed, not seen).
- The runs on the Raspberry Pis with k3s, where 0008 sets its bars.
