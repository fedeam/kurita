# Command line

Every argument the `kurita` binary accepts, every exit status it returns and the signals it
handles, as of 2026-11-28. v0.1.0, released on 2026-12-21, ships `kurita run`;
[0008](../adr/0008-contract-with-kausa.md) was accepted on 2026-12-07.

## Usage

| Command | Output |
|---|---|
| `kurita` | The version line on stdout: `kurita <version>` |
| `kurita -V`, `kurita --version` | The version line |
| `kurita -h`, `kurita --help` | The version line, a one-line description, the status, this usage, the options of `kurita run` and the exit statuses |
| `kurita run --leader-lease <NAMESPACE>/<NAME> [OPTIONS]` | The loop ([The loop](loop.md)) until SIGTERM or SIGINT; its log on stdout, one JSON object per line ([Metrics and logs](metrics-and-logs.md#log-line)) |

The options of `kurita run`, their bounds and defaults, and `POD_NAME`, this replica's identity
on the Lease, are in [Metrics and logs](metrics-and-logs.md#kurita-run). `POD_NAME` is read only
for `kurita run`, and only after `run`; the other commands read nothing.

Anything else (an unknown option or command, a second argument after `--version` or `--help`, an
argument of `run` that fails its check, or `run` without `POD_NAME`) prints `error: ` with the
reason and a pointer to `--help` on stderr, and sends no request.

The image's entry point is the binary and its default argument is `--version`, so
`docker run <image>` prints the version line.

## Exit status

| Status | Meaning |
|---|---|
| `0` | The output was written, or the reader closed the pipe first (`kurita --help \| head -n 1`); for `kurita run`, a shutdown on SIGTERM or SIGINT, the Lease released when this replica held it |
| `1` | `kurita run` could not start (the runtime, the signals, the cluster's configuration, the client or the endpoint's address: one `error` line `kurita cannot start` with that step's word), or its log could not be written (`error: cannot write the log: ` and the write's error on stderr) or the wall clock is outside the years 1970 to 9999 (`error: the wall clock is outside the years 1970 to 9999` on stderr); in both the Lease is not released and expires |
| `2` | A usage error, or stdout could not be written for the version or the help |

## Signals

`kurita run` handles SIGTERM and SIGINT the same way, from before it reads its configuration: no
Incident is taken and no write starts; a write already sent ends within its bound, 10 s; then the
Lease is released within 2 s, and the process exits `0`, within 12 s of the signal
(`SHUTDOWN_BOUND`; [The loop](loop.md#shutdown)). A second signal during a shutdown changes
nothing. Every other signal keeps its default action.
