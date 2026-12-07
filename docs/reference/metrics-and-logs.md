# Metrics and logs

What kurita exposes about itself: its metrics, the endpoint that serves them, the log line, and
the arguments of `kurita run`, as of 2026-11-28. This page fixes the names that
[0008](../adr/0008-contract-with-kausa.md) proposes (points 1, 9 and 12). The code is
`src/metrics/`, `src/log.rs` and `src/cli/`; their tests pin everything listed here, and
`tests/golden/metrics.prom` holds a whole exposition. `kurita run` serves the endpoint and writes
the log on stdout ([Command line](command-line.md)); the leader election counts and sets the three
metrics of the Lease and readiness ([Leader election](leader-election.md)), and the loop all the
others ([The loop](loop.md#metrics-per-event)). No release ships it before 0008 is accepted.

## Metrics

Every series below is rendered from the start, at 0 until counted or set, in this order. Every
label value is from the fixed list shown: **no label takes a value from the cluster**, no
namespace, no name, no text read from an object. The code names a series only through typed
counters and gauges whose values are constants of those lists.

### Counters

| Name | Label: values | Counts |
|---|---|---|
| `kurita_incidents_ignored_total` | `reason`: `too-old`, `at-cap`, `version`, `metadata`, `schema`, `vocabulary`, `name`, `rule`, `too-large` | Incidents set aside without a decision: 6 hours old or more (0008 point 3), or while kurita's count of Remediations is 500 or more (point 8); refused by the Incident parse, by its six reasons (point 1, [Reading incidents](reading-incidents.md#the-reasons)); or a watch line or list item over the source's cap of 4 MiB, or over its JSON value's heap budget ([The Incident source](incident-source.md)) |
| `kurita_incidents_skipped_total` | `reason`: `claimed`, `claimed-full` | Incidents not decided this time: their Remediation's name is already claimed (`AlreadyExists`, point 3), or the 500 names claimed by others that a term remembers are full (point 8) |
| `kurita_decisions_total` | `action`: `none`, `needs-human`, `inspect`, `rollout-undo`, `delete-evicted-pods`, `raise-memory-limit`, `set-image-pull-policy` | Incidents decided, by the record's action id ([Remediation resource](remediation-resource.md)) |
| `kurita_remediation_creates_total` | `result`: `created`, `exists`, `unknown` | Creates of a Remediation: created; `AlreadyExists`, claimed by another writer; no answer known (a timeout, a reset, any other answer) |
| `kurita_remediations_deleted_total` | `reason`: `retention-or-cap`, `retention`, `too-long` | Remediations the sweep deleted, by the selection that chose them: from the whole list (by age, or the oldest past 6 hours at the cap; the selection does not say which), from a partial list (by age only), from a complete list of more than 2,000 (the oldest past 6 hours) |
| `kurita_events_created_total` | `result`: `created`, `exists`, `failed` | Creates of the `Proposed` Event (point 10) |
| `kurita_leadership_changes_total` | `to`: `leader`, `standby` | Times this process became leader or stepped down to standby |
| `kurita_lease_errors_total` | `call`: `get`, `patch` | Failed calls on the Lease; conflicts are not errors |
| `kurita_watch_relists_total` | none | Lists of the Incidents after the first of a term (0008 bar 4), but the list after a wait for `404` or `403` |
| `kurita_watch_restarts_total` | none | Watches of the Incidents started again after one failed: an error, a refusal or an early end, not the renewal at a watch's timeout or at its lifetime of 330 s (bar 4) |
| `kurita_incident_fields_skipped_total` | none | Fields of `spec` kurita does not know, skipped by the Incident parse, summed over the Incidents the source hands to the loop, decided or not (0008 point 1, [Reading incidents](reading-incidents.md#unknown-fields)) |

A counter saturates at 2^64 − 1.

### Gauges

| Name | Value |
|---|---|
| `kurita_leader` | 1 while this process holds the Lease and acts, 0 on standby. It starts at 0 |
| `kurita_incident_source_ready` | 1 while kausa's Incident resource is installed and listed, else 0 (0008 point 9) |
| `kurita_ledger_ready` | 1 while this term's list of the Remediations gave a ledger, else 0 (point 8) |
| `kurita_remediations_listed` | The count the cap reads: the listed Remediations, plus kurita's creates, minus its deletes |
| `kurita_remediations_future` | The listed Remediations dated after the list was made: clock skew (point 8) |

## Endpoint

One address, `--metrics-address`, `[::]:9090` by default. Each connection is answered once and
closed:

- kurita reads at most 1,024 bytes, up to the first line end, within 2 seconds. A client that
  sends no line end in time gets no answer; a line longer than 1,024 bytes is answered from what
  fits. Only the method and the path are read; a query is dropped.
- The answer is written within 2 seconds, with `content-length` and `connection: close`.

| Request | Status | Body |
|---|---|---|
| `GET /metrics` | `200 OK`, `text/plain; version=0.0.4` | The exposition above |
| `GET /healthz` | `200 OK` | `ok` |
| `GET /readyz`, ready and holding the Lease | `200 OK` | `ready` |
| `GET /readyz`, ready and not holding it | `200 OK` | `standby` |
| `GET /readyz`, before it is ready | `503 Service Unavailable` | `starting` |
| `GET` of another path | `404 Not Found` | `not found` |
| Another method | `405 Method Not Allowed` | `method not allowed` |

The bodies end with a line end. Each connection holds its stream, a 1 KiB buffer and one
rendering for up to 4 seconds; the loop answers at most 8 at once (`MAX_CONNECTIONS`), in the same
`select!` as the Lease's renewals. With all 8 taken, the next connection is accepted in place of
the oldest that has not sent its request line, which is closed with no answer; only when all 8
have sent theirs does the next wait in the listener's backlog until one ends, within 2 seconds
([The loop](loop.md#the-endpoint)).

## Log line

One JSON object per line, as kausa's, written in a single write:

```json
{"ts":"2026-11-18T11:06:40Z","level":"warn","msg":"ignored","namespace":"team-a","reason":"too-old"}
```

- `ts`: the time, in UTC to the second. `level`: `info`, `warn` or `error`. `msg`: a fixed text.
- Then the fields, in the alphabetical order of their keys. A field named `ts`, `level` or `msg`
  is dropped, and so is a second field with the same key.
- A field's value is a number, a fixed word (a reason's or an action's id, for example), or a
  namespace or an object's name that the API server validated. **No other value read from the
  cluster is logged.**
- Every string goes through the JSON serializer, which escapes quotes, backslashes and control
  characters, so no value can end the line or add a field.

## `kurita run`

The arguments `kurita run` takes. A value is the next argument
(`--namespace dev`), as in kausa; `--namespace=dev` is refused with an error that says so.

| Argument | Value | Default | From |
|---|---|---|---|
| `--leader-lease <NAMESPACE>/<NAME>` | A namespace name and a Lease name | Required | 0006 point 10 |
| `POD_NAME` (environment) | This replica's identity on the Lease: a Pod name | Required | 0006 point 10 |
| `--namespace <NAME>` | A namespace name; repeat for more, up to 32 | Every namespace | 0006 point 11 |
| `--remediation-days <N>` | Whole days, 1 to 65,535 | 7 | 0008 point 8 |
| `--gitops-marker <KEY>` | A label or annotation key, added to kurita's own; repeat for more, up to 16 | None | 0006 point 6 |
| `--metrics-address <ADDR>` | An IP address and a port, no host name | `[::]:9090` | 0008 point 12 |

A missing or empty value, a flag given twice (or a namespace or a key given twice), an unknown
option, an argument that is not an option, or a value out of its bounds is a usage error: one line
with a fixed text. An argument appears in it cut to 64 characters, with every character that is
not ASCII graphic or the ASCII space written as its escape (`\n`, `\u{202e}`, `\u{e9}`). The
bound of 32 namespaces is kausa's for its own `--namespace`; the bound of 16 marker keys is
kurita's own, more than twice the six keys it knows by itself.

## Not verified

- **The limit on writing the answer has no test.** It needs a client that stops reading while the
  answer is still being written. On loopback the kernel takes the whole answer, about 4 KiB, at
  once, even with a send buffer of 1 byte asked for on the listening socket and a receive buffer
  of 1 byte on the client's (tried on macOS), and the answer is not grown for a test. The kind
  tests tried it across the Pod network, on Linux, with the same result: a client in another Pod
  that asked for a receive buffer of 1 byte (the kernel gave it 2,304), sent one request and read
  nothing for 10 s had 1,152 bytes queued unread, the connection still open, and then read the
  whole answer, 4,430 bytes; the rest had waited in kurita's send buffer, so the write never
  blocked and the limit was not reached. The limit rests on reading `answer`. The read limit is
  tested: a client that sends one byte every 200 ms is closed within one limit.
- **The exposition against a Prometheus server,** which CI does not run: the `ci` image runs
  `promtool check metrics` on the golden file, which lints names and types, not a scrape.
- **The endpoint behind a scraper.** Behind the kubelet's probes it was seen in kind (node
  v1.36.4): the chart's probes passed on both replicas, and `/readyz` answered `200` with
  `ready` on the leader and `standby` on the other, and `ready` before the Incident resource
  existed; the checks read `/metrics` through the API server's proxy.
