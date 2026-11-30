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
  `creationTimestamp` in etcd; and a forced relist that cuts the leader's connections to the API
  server's service address for 12 s.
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

## Where the task and 0008 differ

0008 wins where they differ:

- **Bar 4** in 0008 is kausa's and kurita's together. The script measures kurita's side only;
  kausa's needs kausa.
- **Bars 6 and 7** are set on k3s, bar 7 on the oldest supported version. A kind run on v1.36.4
  is reported as kind's, and not as the bar.
- **Bar 9** in 0008 also asks that no record younger than 6 hours be deleted. The script checks
  it beside the creates and Events the task names.

## Follow-ups

- Run every mode of `measure.sh` in kind once Docker has free disk, and `measure-crd.sh` again
  from a committed tree; the commands are in the research note's "Not measured".
- The runs on the Raspberry Pis with k3s, where 0008 sets its bars.
