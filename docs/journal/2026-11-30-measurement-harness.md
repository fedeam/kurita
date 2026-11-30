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

## Request: run kurita next to kausa

Until now kurita was tested against Incidents made by hand. Run it in kind next to kausa, which
detects a failure and writes the Incident itself: kausa from its chart and image at a given
commit, kurita as the end-to-end tests install it, with checks on the schema, on who writes and
reads what, and on a crash loop end to end; bar 10 of 0008 as a mode; the bounds pinned against
kausa compared with its schema and code.

## What was done, with kausa

- **`tests/e2e/lib.sh`:** the build, the load of the images and kurita's install moved there from
  `run.sh`, so both scripts share them.
- **`tests/e2e/with-kausa.sh`:** kausa at `62cfccee1f5dfbdde794290b434ed12afb7d7471`, image
  `sha256:2ccd4ee252c811be6ee97c5ef66ebcaea75fbed2028605b8d5d6c32abc040ec8`, installed from its
  chart with incidents, the report of remediations and json notifications, posted to kausa's own
  webhook receiver (`tests/e2e/fake_endpoint.py` of kausa's checkout, run unchanged from a
  ConfigMap). It does not apply `tests/e2e/incident-crd.yaml`: it compares that file's schema
  with the one kausa's chart installs and fails if they differ. The checks, then a `bar10` mode.
- **Docs:** the how-to's section [With kausa](../how-to/run-the-kind-tests.md#with-kausa), the
  research note's [With kausa](../research/2026-11-30-v0.1-measurement.md#with-kausa) and its
  "Not measured", [Reading incidents](../reference/reading-incidents.md) ("Seen with kausa", and
  its "Not verified" narrowed to what kind did not show), 0008's "Seen in kind", `CHANGELOG.md`
  and this page.

## What ran, with kausa

- The checks, four times in kind: three in the cluster scope, the first stopped by a bug in the
  script (a `kubectl` answer of NotFound inside a pipe ended it under `pipefail`, fixed) and the
  last at `661e05e`, and one in the namespaced scope. Every other run passed:
  - the schemas equal;
  - kausa's gauge of its source of Remediations 0 before kurita, 1 within 2 s after it;
  - 104 rows of `kubectl auth can-i` answered `no` in each scope: neither writes the other's
    resource or `incidents/status`, neither reads a Secret or a ConfigMap;
  - `view`, `edit` and `admin` reach `incidents` with `get`, `list` and `watch` only, through
    `kausa-incident-reader`;
  - from the crash-looping Deployment's create, kausa's Incident after 17 to 21 s, kurita's
    Remediation and `Proposed` Event within a second of it, kausa's `remediation` message after
    48 to 53 s, with the record's action and time and the result `proposed`, behind a `detected`
    message the receiver refused once on purpose;
  - the same failure again: nothing more from either.
- **The record by hand,** against 0008's trust statement, reported and not decided: `edit` alone
  cannot create a Remediation. A subject of the workload's namespace given `create` on
  `remediations` there, with kurita stopped, wrote a `needs-human` record naming kausa's
  Incident: kausa sent one `remediation` message for it within 2 s, as for kurita's own. A record
  naming an Incident kausa never created was counted as ignored, `incident-unknown`, and sent
  nothing. kurita, started again, counted the Incident `claimed`, sent no create and wrote no
  Event. Both match the trust statement: such a writer can make kausa send one false message per
  Incident and take kurita's claim first.
- **The pinned bounds:** no difference between kurita's bounds and kausa's schema and code at
  `62cfcce`; the 32 fact reasons in the same order. Two places where kurita is stricter, not
  different: kurita requires a real calendar date, where kausa's schema checks the pattern only;
  and the Deployment's generation has no maximum in kausa's schema beyond the integer's.

## Where the task and 0008 differ, with kausa

0008 wins where they differ:

- **Bar 4's half with kausa** is set on the hardware and in kind with 10,000 Pods, and asks for
  1,024 Incident creates in a row, which kausa's table of 500 refuses past 500. Not run; listed
  under the research note's "Not measured".
- **Bar 10** takes about 2 h 10 min with its defaults, past the 30 minutes the task allowed. Not
  run in full; its command is under "Not measured". A first small run stopped before kurita's
  install, the mode not creating kurita's namespace (fixed in `5129d4c`); the second, with 3 Jobs
  a phase, passed in 1,362 s, below the table's 500, so neither the cap nor the sweep was
  reached.

## Follow-ups, with kausa

- The test `the_fact_reasons_pinned_to_kausa_25e048d` (`src/incidents/tests/pins.rs:62`) still
  names the older commit, while the list now also matches `62cfcce`.
- kausa's own end-to-end tests name `tests/e2e/fixtures/kurita-remediation-crd.yaml`, which is
  not tracked at `62cfcce`.
- Bar 10 in full, and kausa's Incidents for the detections other than `D001`.
