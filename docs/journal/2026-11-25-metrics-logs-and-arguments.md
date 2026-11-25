# 2026-11-25 — Metrics, logs and arguments

## Request

Write what `kurita run` will take and what kurita will expose about itself (the arguments, the
metrics with their endpoint, and the log line) as libraries the binary does not call, with no new
crate and no change to the binary.

## What was done

- **`src/cli/`:** `parse_run` turns the arguments of `kurita run` and `POD_NAME` into a
  `RunConfig`: the Lease (`--leader-lease <NAMESPACE>/<NAME>`), this replica's identity, the
  namespaces (up to 32, kausa's bound), `--remediation-days` (1 to 65,535, default 7), the extra
  GitOps marker keys (up to 16) and `--metrics-address` (an IP address and a port, default
  `[::]:9090`). Every error is one line with a fixed text, the argument cut to 64 characters with
  its control characters escaped. Unlike kausa, a flag given twice is an error, not the last one
  kept, and `POD_NAME` must be a valid Pod name.
- **`src/metrics/`:** the registry, ported from kausa's: fifteen families, every series rendered at
  0 from the start, in a fixed order, with a golden file of the whole exposition
  (`tests/golden/metrics.prom`). Label values are constants of closed lists, reached only through
  typed counters and gauges, so no value from the cluster can name a series. The endpoint
  (`/metrics`, `/healthz`, `/readyz`) is kausa's, answered by hand over one `TcpStream` within
  1,024 bytes and 2 seconds each way, tested over a loopback listener.
- **`src/log.rs`:** one JSON object per line, as kausa's: `ts`, `level`, `msg`, then the fields by
  key, in one write. A field is a number, a fixed word, or a namespace or name of the core's
  checked types; no constructor takes other text. A test feeds quotes, line ends and control
  characters to the message, a value and a key, and gets one line with exactly the fields given.
- **`Cargo.toml`:** kurita asks tokio for `net` and `io-util`, for the endpoint, beside `time`. No
  crate is added and `Cargo.lock` does not change. `io-util` was not in the normal build before:
  the message of the commit that adds the metrics says kube-client already enabled both, which is
  true of `net` only.
- **The reference** is [Metrics and logs](../reference/metrics-and-logs.md). The binary,
  [Command line](../reference/command-line.md) and invariant 1 of `ARCHITECTURE.md` are unchanged.

## Decisions

- [0008](../adr/0008-contract-with-kausa.md), which is `proposed` and so was edited in place, gets a
  last point, 12, "What kurita exposes about itself": the endpoint and its paths, each metric in a
  clause, the rule that no label and no log field carries a value from the cluster other than a
  validated name in a log field, and the flags of `run` with the ADR point each comes from. Point 8
  bounds `remediations.days` at 65,535, the most the ledger's count of days holds. Nothing is
  renumbered.
- **Readings where no ADR speaks,** each in the code and the reference:
  - The log's time key stays `ts`, kausa's name for it.
  - At most 16 extra marker keys: kurita's own bound, more than twice the six it knows.
  - The deleted Remediations are counted by the ledger's three selections (whole list, partial
    list, list too long); an age and a cap deletion from the whole list are not told apart, which
    would need a change to the ledger.
  - `kurita_remediations_listed` is the count the cap reads; `kurita_leader` starts at 0, on
    standby, where kausa's starts as leader.
  - A relist is a list of the Incidents after the first of a term; a restart is a watch started
    again after one failed, not the renewal at a watch's timeout.

## Follow-ups

- The part that builds the client and the loop: route `run` in the binary, open the endpoint with a
  bound on concurrent connections (`Metrics` is not `Sync`), write the log to standard output, and
  count each metric where it happens; it asks tokio for `rt`, `macros` and `signal` then.
- The Incident parse registers its own reasons on `kurita_incidents_ignored_total`.
- Not verified: the exposition against `promtool`, which waits for the chart's CI step.
