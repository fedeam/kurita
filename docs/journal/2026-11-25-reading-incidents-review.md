# 2026-11-25 — The Incident reader, metrics, election, requests, source, Event and Helm chart

## Request: the Incident reader's review

Apply one round of corrections from a review of the Incident parse of 2026-11-24
([Reading incidents](../reference/reading-incidents.md)), compared with kausa's main and with
kausa's implementation of its ADR 0028, not merged yet.

## What the review found

- `missing` was read as optional, an absent `missing` taken as the empty set, where kausa's
  implementation of its ADR 0028 requires it and 0028's sketch does not mark it optional. The
  length bound of `missing` had no test of its own: the one case longer than 2 also repeated a
  code, which the set check refuses alone.
- R9 had a test for an `object` UID that `regarding` lacks, and none for the reverse.
- `LogRate::admit` did not say where its `now` comes from.
- 0008 disagreed with itself on `deployment`: point 1 has it present exactly for `D014`, while
  point 4 still listed "no `deployment` for `D014`" as an input the comparison meets, and point 11
  read "`D014` only".
- 0008 point 1 did not say that `missing`, `metadata.uid` and `metadata.creationTimestamp` are
  required, nor why the last two are; it listed two of kausa's refusal reasons where kausa's
  implementation has three; and it did not say that kausa creates no `D014` Incident without the
  generation.
- The reference page cited lines of kausa's 0028 one off for the envelope and the name rule, and
  cited 0008 for `metadata.uid` at a line that does not say it. Its `object.apiVersion` row did
  not say that the version is a DNS-1035 label or that only the whole has a bound.
- The status paragraphs and the dependency comments did not count the Incident parse.

## What was done after the Incident reader's review

- **The parse:** `missing` is required; an Incident without it is `schema`. Tests: an absent or
  `null` `missing` for two detections; two codes and an unknown third, `schema` by the length
  alone; a `regarding` with a UID against an `object` without one, `rule`.
- **`LogRate::admit`:** its `now` is always kurita's own clock, never a time read from an
  Incident.
- **0008, edited in place** (it is `proposed`): point 1 states the four facts above; point 4 says
  that a `D014` Incident without `deployment` never reaches the comparison, since the parse
  ignores it with `rule`; point 11 reads "exactly for `D014`". The decision core is unchanged.
- **The reference page:** every line of 0028 it cites checked against kausa's main, every line of
  0008 against its new text; the `object.apiVersion` bound written out; the log rate says that
  within one reason a minute's line names its first ignored Incident and the counter counts each.
  "Not verified" names what follows kausa's implementation of 0028 rather than its merged text,
  and kausa's `apiVersion` pattern.
- **Elsewhere:** the status paragraphs (README, CONTRIBUTING, the development how-to, SECURITY,
  the crate's comment), the comments on `serde_json` and the tokio dev-dependency, and links to
  the reference page from [Live reads](../reference/live-reads.md) and
  [The Remediation resource](../reference/remediation-resource.md).

## Decisions on the Incident reader

- `missing` is required, in the parse and in 0008 point 1
  ([0008](../adr/0008-contract-with-kausa.md)).
- `deployment` is present exactly for `D014` in every point of 0008; the core's own check for a
  `D014` with none stays, as a defence.
- **R9 by the kind's text, held back.** The review asked that R9 compare `object.kind` with
  `regarding`'s kind as text, so that an `object` of another group with the kind `Job` passes R9
  and becomes `Other` for the core. That was not done: for `D008` with `owner-lookup-failed`, the
  core reads the `batch/v1` Job named by `regarding` and compares only the UIDs present, so an
  `object` of another group with no UIDs could lead to `inspect` on a `batch/v1` Job that is not
  the Incident's object, not to `needs-human{unconfirmable}`. Making it `unconfirmable` needs a
  change in `src/decision/`, outside the parse; R9 keeps comparing the kinds through
  `Target::object_kind`, and such an Incident is `rule`.

## Follow-ups of the Incident reader

- Whether R9 should compare the kinds as text, with the core's `D008` path changed to answer
  `unconfirmable` for an `object` that is not `batch/v1` `Job`: a decision on the core first.
- At the end-to-end test of the two charts: R4, the bound of `deployment.revision`, the lower-case
  UID pattern and R7 to R9 against kausa's merged schema and check, and kausa's `apiVersion`
  pattern against kurita's.

## Request: the arguments, the metrics and the log

Write what `kurita run` will take and what kurita will expose about itself (the arguments, the
metrics with their endpoint, and the log line) as libraries the binary does not call, with no new
crate and no change to the binary.

## What was done for the arguments, the metrics and the log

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

## Decisions on the arguments, the metrics and the log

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

## Follow-ups of the arguments, the metrics and the log

- The part that builds the client and the loop: route `run` in the binary, open the endpoint with a
  bound on concurrent connections (`Metrics` is not `Sync`), write the log to standard output, and
  count each metric where it happens; it asks tokio for `rt`, `macros` and `signal` then.
- The Incident parse registers its own reasons on `kurita_incidents_ignored_total`.
- Not verified: the exposition against `promtool`, which waits for the chart's CI step.

## Review and corrections

A review of the branch found these, each corrected in its own commit:

- **The endpoint's bounds were not pinned.** A test now pins `MAX_REQUEST_LINE` at 1,024 and
  `IO_TIMEOUT` at 2 seconds, and another sends one byte every 200 ms with no line end: the
  connection closes between one and two limits after it opens, so the limit is on the whole line,
  not on each read. Moved onto each read, that test failed after about 10 seconds.
- **The limit on writing the answer has no test.** It needs a client that stops reading while the
  answer is being written; on loopback the kernel takes the whole answer, about 4 KiB, at once,
  even with 1-byte socket buffers asked for (tried on macOS), and the answer is not grown for a
  test. The tests module and the reference's "Not verified" say so.
- **A repeated `--gitops-marker` was shown whole,** up to 317 characters, where every other
  argument is cut to 64. Both repeated messages, the marker's and the namespace's, now go through
  the same cut, with exact texts and the hostile test's bound on each.
- **Only control characters were escaped.** An argument now keeps a character only if it is ASCII
  graphic or the ASCII space; every other one, bidirectional overrides (U+202E, U+2066), U+200B
  and any non-ASCII letter included, is written as its escape.
- **A log field's word was closed only by convention:** a leaked `String` gives a
  `&'static str`. `clippy.toml` now refuses the three leaks; `Field::word`'s doc and the rule in
  `AGENTS.md` say what holds and that a `static` filled at run time is left to review.
- **The HELP of `kurita_remediation_creates_total`** called `unknown` a timeout only; it now says a
  timeout, a reset or any other answer, as the ledger does. The golden file was regenerated, and
  its test says how.
- **0008 point 12** said "each read and write within 2 seconds"; it now says the request line
  within 2 seconds and the answer within 2 seconds. It and the reference cited point 3 for
  `claimed-full`, which point 8's last paragraph states; they cite point 8 now.
- **The status paragraphs** of the README, `CONTRIBUTING.md`, `AGENTS.md`, the architecture page
  and the development how-to now name these libraries, and the how-to the loopback tests and the
  golden file's regeneration. The changelog's bound on `remediations.days` moved to `Changed`.

## Follow-ups from the review

The part that serves the endpoint must bring:

- a cap on the connections answered at once, as kausa's 8;
- the threat model in `SECURITY.md` naming the endpoint, once the loop serves it;
- a kind test that fills those slots and checks that `/healthz` still answers.

## Leader election

The election of 0006 point 10, as a library the binary does not call
([Leader election](../reference/leader-election.md)): `src/leader/pure.rs` for the rules and the
three patch bodies, `src/leader/mod.rs` for the calls, the drivers, the metrics and the log.

What was ported from kausa's election (its ADR 0019 and `src/leader/`), and what changed:

- **The same rules, timings and patches.** A standby takes the Lease when it is free, its own, or
  its version has stood still for 30 s; a leader acts until 20 s after it sent its last good
  renewal, with the deadline raced first; one read after a conflict; one release at shutdown.
- **Only the version and the holder are read.** kausa also reads `leaseTransitions` and writes
  it plus one on each acquire; kurita does not write it, so the stored count stays as it is.
- **The drivers log and count the changes themselves** (`leading`, `leadership lost`), where
  kausa's loop does; a release's failure is counted, but a conflict.
- **Errors are closed words** (`forbidden`, `not-found`, `timeout`, `other`) with the status at
  most, logged at most once a minute while they last and counted every time. A `200` without a
  version is an error of its call, not logged on every read.
- **The tests run on paused time,** at the real timings, instead of scaled timings on the wall
  clock; a fake API server on loopback checks both requests.
- **`read_capped` is shared** with the live reads (made `pub(crate)`, unchanged), and tokio's
  `macros` is enabled for the biased `select!`; no crate is added.

Decisions where the ADRs are silent:

- **The leader's readiness is the loop's.** A standby marks the replica ready at the first read
  that leaves it a standby, as kausa's; one that takes the Lease at its first read is not marked
  ready by the election.
- **A release is not a leadership change** in `kurita_leadership_changes_total`.
- **`KubeLease` takes a plain `kube::Client`,** which must be built with kube's retry layer off:
  the live reads' `LiveClient` is private to them.
- **The body cap is 64 KiB,** two orders of magnitude above what kurita and the chart write.

**0006 point 10 does not hold for the Lease.** It says every write carries the object's UID and
`resourceVersion`; a patch of the Lease carries the `resourceVersion` only, which already refuses
a stale write and, as a hypothesis, a recreated Lease. 0006 is not changed here: the maintainer
decides whether its sentence is narrowed to the record's writes.

Follow-ups:

- the loop that runs the election, in the order the reference gives, with each write bounded by
  `WRITE_BOUND` and asked of `Term::holds`;
- the chart's Lease and its Role, with `get` and `patch` on its name only;
- a check in kind that a recreated Lease refuses a patch built from the old version.

## Leader election, after review

A review of the election found gaps in its tests, two faults in the code and sentences that did
not hold. What changed:

- **Three tests pin what nothing pinned:** a term held after an acquire counts from when the
  acquire was sent, the renewal after a conflict counts from when it was sent, and a conflict on
  an acquire marks the standby ready by itself. Each fails when the line it pins is changed by
  hand.
- **A `resourceVersion` of `"0"` is refused** like an empty one: as a hypothesis read in the API
  server's source, it is no precondition. No API server stores it, so refusing it costs nothing.
- **The change is counted and `kurita_leader` set or cleared before the line is written.** A log
  that cannot be written returned before them, leaving the gauge behind the term. An `Err` from
  `standby` or `hold` leaves the term as it is, to end by its own clock; the caller stops writing.
- **The ADRs say which precondition each write carries.** The paragraph above left 0006 for the
  maintainer; the decision is that the Lease's patches stay as they are and the ADRs say what is
  true. 0008 point 3 says that a patch of the Lease carries its `resourceVersion` only and a
  create carries neither, and lists the recreated Lease's version under "Not verified"; 0006 gets
  an update appended at its end.
- **A crashed leader is replaced within 40 s, not 35 s,** as kausa measured (35.14 s) and
  corrected in its ADR 0019: the standby reads the clock after each read returns, so the take can
  wait one more read.
- **The compile-time bound does not cover the take at once.** Whoever can patch or delete the
  Lease can empty its holder or recreate it; a standby then takes it while the old leader's term
  holds, for at most `RENEW_DEADLINE`. kausa has the same rule; 0008 point 3 bounds the harm to a
  duplicate read or a refused create. The reference lists it under its limits.
- **The reference says** that a renewal's unusable answer is not counted, and that an acquire
  answered with one is an error though written, retaken at the next read.

Corrections of this page:

- The election's tests do not use "a fake API server on loopback": the fake is a function behind
  the Kubernetes client, with no socket.
- kausa writes `leaseTransitions` "plus one when the holder changes" (its ADR 0019, line 77), not
  on each acquire.
- tokio's `macros` is already asked, by the election; the loop still asks for `rt` and `signal`.

Not verified:

- nothing here ran against a cluster;
- that a Lease deleted and installed again has a version none of the old one's had;
- that the API server reads `"0"` as no precondition (read, not run);
- the Role's behavior with `resourceNames`, which is kausa's measurement in kind;
- that `KubeLease` gets a client built with kube's retry layer off: the part that builds the
  client must test it.

## The requests about the record

The four requests kurita sends about its record and the `Proposed` Event, as a library the
binary does not call, `src/record_requests/`
([The Remediation resource](../reference/remediation-resource.md#the-requests)): the list of
Remediations into a `ListReader`, a Remediation's create and delete, and an Event's create. They
decide nothing, keep nothing between calls, count nothing and log nothing.

What was built:

- **The list,** in pages of 5, each under the live reads' 8 MiB cap and 10 s timeout, each item
  reduced where it is parsed to the seven fields the ledger reads and handed on, so no page is
  held as a value. A page that fails in any way, a refused `continue` included, ends the list
  incomplete with no further request; so do 4,032 pages.
- **The creates,** a Remediation's and an Event's, each one `POST` with strict field validation
  within the election's `WRITE_BOUND`. A `409` is `AlreadyExists` only when its Status's `reason`
  is that word, read under a cap of 4 KiB; every other answer of a Remediation's create is
  `Unknown`, of an Event's `failed`.
- **The delete,** one `DELETE` with the UID and `resourceVersion` preconditions; only `200` and
  `202` are `Deleted`, the one result the loop passes to `Ledger::deleted`.
- **Shared with the live reads:** the readers of a list's keys and of its `continue` token
  (`Equals`, `KeyName`, `ListMeta`), made `pub(crate)` and otherwise unchanged; `read_capped`, which
  the election had already shared. No crate is added; the binary does not change.

Decisions where the ADRs are silent:

- **The page size follows from the record's bound:** 5 records of etcd's default 1.5 MiB and the
  list's own fields fit in 8 MiB, 6 do not; both are checked when the crate compiles.
- **The page bound is 20,000 records,** 0008's longest worked example, plus one page per listed
  namespace. A longer list is incomplete: nothing is decided, and only the sweep by age runs, so
  the silence of a list over 20,000 lasts until enough records reach `remediations.days`. 0008
  point 8 now says so.
- **The items of a page that fails** have already reached the reader and the sweep by age when it
  fails; the list is then incomplete, so the reader gives no ledger.
- **A namespaced page with an item of another namespace** is not the answer asked for: the list
  is incomplete.
- **The Event's create asks for strict field validation** too.
- **The adapters take no `Term`:** the loop asks it right before each write, as the election's
  reference says.

0008, edited in place: point 3 says what `AlreadyExists` is; point 8 says which deletes are
kurita's own and how the list is paged and bounded, with the cost; the trust statement, the costs
and the consequences carry the case past 20,000; "Not verified" gains the answers of the writes,
and says that the loop, not the list's request, settles how often kurita lists.

Not verified:

- nothing here ran against a cluster: the tests feed a fake API server, a function behind the
  Kubernetes client with no socket;
- the real bodies of a `409` `AlreadyExists`, of a `409` from a failed precondition and of a
  `422` from the schema, which wait for the tests in kind;
- that a Remediation's JSON in a page is no larger than what etcd stores;
- that the client given to `RecordClient` has kube's retry layer off, as with the election's: the
  part that builds the client must test it.

## The requests about the record, corrected

A second pass over the requests found three faults in the code, two rules no test pinned, and
sentences of 0008 that understated a cost. What changed:

- **The list counts the records it hands on.** It stopped only at 4,032 pages, so in the cluster
  scope up to 20,160 records ended complete. It now ends incomplete, with no further request,
  after the page that takes it past 20,000 (`MAX_LIST_RECORDS`); the page bound stays as the
  backstop against short pages. Tests pin a list of exactly 20,000, complete, and one past it in
  both scopes, incomplete.
- **The client's type holds the single send.** `RecordClient::new` took any kube `Client`, and
  kube's default config resends a request answered `429`, `503` or `504`: a create answered `504`
  and then `409` `AlreadyExists` would drop kurita's own entry. It now takes a `LiveClient`, which
  only `live_reads::client` builds, with the retry layer off; the tests build theirs through a
  constructor that exists only under `cfg(test)`. A test pins that a create answered `504` is sent
  once. This settles the item "Not verified" above for this module.
- **A listed scope with no namespace ends incomplete,** with no request. It gave a complete, empty
  ledger, a full budget from nothing read; only `RunConfig` checks that a list names a namespace.
- **Two tests pin what nothing pinned:** an item with no namespace in a namespaced page ends the
  list incomplete, and a leaf of the projection that is a number or a bool is kept as nothing.
- **0008 point 8 and the reference** say that the sweep by age sees only the first records in the
  list's order, so young records at its head hold the silence past 20,000 whatever older records
  follow; that one list takes at most 4,032 pages of 10 s, about 11.2 hours, and bounding it
  against the term is the loop's; that a `200` to a delete may leave a record with a finalizer; and
  that the page of 5 rests on the datastore's limit on one object. The reference also says that the
  delete's URL ends in an empty query, its own form, not H4, and that `Other` comes with no status
  code when the request cannot be sent.

Each new test was checked by changing the rule it pins by hand: it failed, and passed again once
the rule was put back.

Not verified:

- nothing here ran against a cluster;
- the list's order, by namespace and then by name, which is etcd's key order as read, not run;
- that a delete answered `200` leaves a record with a finalizer in place;
- the largest Remediation the supported k3s accepts, and whether a page of five passes 8 MiB;
- the forms of the URLs: the list's leading empty pair and the delete's empty query.

## The source of Incidents

The list and the watch of kausa's Incidents, as a library the binary does not call,
`src/source/` ([The Incident source](../reference/incident-source.md)): a pure state machine per
stream, and a thin adapter that sends what it asks for and feeds it every answer, byte and
deadline. It counts nothing, logs nothing and holds no ledger; the loop gets closed events from
one call, `Source::next`.

What was built:

- **Two requests only,** `list` and `watch` of `incidents`, one stream across the cluster or one
  per listed namespace, at most 32. The list in pages of 10, read item by item under a cap of
  4 MiB an item; the watch with bookmarks and `timeoutSeconds` of 290, from the list's
  `resourceVersion`, then from the last one read. A test compares every request the source can
  build with 0006 point 11 and 0008 point 7, and the fake API server checks each request it gets.
- **Watch lines** reassembled across frames; a line over 4 MiB skipped to its newline without
  being kept, as one `too-large`; a stream holds at most one line's cap. Tests split a body and a
  page at every byte.
- **The answers:** `404` not installed and `403` forbidden, each a list after 60 s; `410` on a
  `continue` or in the watch, a list after 5 s; every other failure of a list, a list after 60 s;
  a failure of a watch, a restart from the last `resourceVersion` after 5 s, and a list if that
  restart fails before any event. No body but a `200`'s is read.
- **The queue** of 1,000, one entry per name, a newer read replacing the waiting one in its turn;
  a new name dropped while full, reported as `Overflow`, and read again by a relist forced once
  the queue is empty, at most once a minute. One entry weighs at most 2,392 bytes, the full queue
  2,392,000.
- **Cancel safety:** the future of `next` holds nothing; the request in flight, the body, the
  frame and the timer live in the `Source`. The tests run every script of the fake API server
  with the future dropped after each poll and in a `select!`, and compare the events, the
  requests and when each body was closed. No task is spawned, and a test counts them.
- **`kurita_incidents_ignored_total`** gets the parse's six reasons and `too-large`, in a commit
  of its own, with the golden file.
- **Shared with the live reads:** the heap budget of a JSON value (`Budget`, `Budgeted`) and the
  `continue` token's reader, made `pub(crate)` and otherwise unchanged. No crate is added; the
  binary, `src/incidents/`, `src/remediation/` and `src/decision/` do not change.

Decisions where the ADRs are silent:

- **Every retry waits:** 5 s before a restart or a list after `410`, 60 s after a failed list,
  `404` or `403`. A restart that fails before any event relists, so a broken watch never loops.
- **A `410` on a first page is a failure,** not a relist: a list with no `resourceVersion` asked
  for none.
- **A clean end 280 s or more after the answer is a renewal,** neither a relist nor a restart, so
  bar 4 counts only failures; an earlier end, or one in the middle of a line, is a restart.
- **A watch silent for 330 s is dead:** the server ends every watch within 290 s.
- **An overflow forces a relist only once the queue is empty, at most once a minute,** and only on
  ready streams.
- **Hostile input:** a watch line that is not JSON restarts the watch; a list item that is not
  JSON, or of another namespace, fails the whole list. A writer of such items can hold the source
  failing as long as they stay, and the state shows it.
- **A `resourceVersion` is digits only, at most 20,** the digits of a `u64`.

0008, edited in place:

- Point 1 says how kurita reads the Incidents: the paged list, the watch, the queue of 1,000 with
  its overflow read again by a relist, and that bar 4's 1024 creates in a row overflow it only if
  kurita decides them more slowly than they come; and that a line or item over 4 MiB is
  `too-large`.
- Point 12 names the six reasons the parse adds and the source's `too-large`.
- "Not verified" gives the memory of the list and the watch, computed: about 14.3 MiB at the worst
  moment across the cluster and 138.3 MiB in 32 namespaces, where it said no figure could be given
  without code; the test in kind stays.

The citations of 0008 in [Reading incidents](../reference/reading-incidents.md) past point 1
(points 3, 8 and 9) pointed at lines that had moved; they cite the current lines now.

Not verified:

- nothing here ran against an API server: the tests feed a fake one, a function behind the
  Kubernetes client with no socket;
- a real watch's bookmarks, its end at `timeoutSeconds`, the body of its `410` `ERROR` event, how
  the server treats a watcher that does not read, and `limit` and `continue` on a list of a
  CustomResourceDefinition, which wait for the tests in kind;
- the memory, computed and not measured, and how large a frame hyper hands the source.

Follow-ups:

- the loop that polls `next` beside a decision, counts each event and logs it;
- a page's timeout of 10 s runs while the loop does not poll, so a decision longer than that fails
  the page in flight and relists after 60 s: the loop decides whether to poll during a decision;
- `Overflow` has no metric in 0008 point 12;
- bar 4 measures whether the queue of 1,000 holds 1024 creates in a row.

### The source of Incidents, corrected

A second pass over the source found no fault above minor ones, and these changes followed. Where
they differ from the decisions above, these hold.

- **Nesting is a size.** An Incident nested deeper than 64 levels (`MAX_DEPTH`; a watch line one
  more) made the JSON reader, which stops at 128, call it not JSON: the list failed for as long as
  it stayed. The source now counts the depth over the bytes, strings skipped, and ignores such an
  item or line alone as `too-large`, the list or the watch going on. A test pins that the reader
  reads everything at the cap.
- **A dropped Incident is always read again.** The forced relist waited for an empty queue, which
  a writer could hold off, and skipped streams that were not ready. Now every stream starts a list
  from its first page after a drop: once the queue is empty, or 300 s after the oldest drop not
  yet settled (`OVERFLOW_RELIST_BOUND`), never sooner than a minute after the last; a list whose
  first page was asked before the drop does not count, and a stream that waits for a list keeps
  its wait.
- **A stream holds one buffer's cap,** both buffers dropped when any request starts.
- **A list reads at most 500 pages** (`MAX_PAGES`); a `continue` on the 500th fails the list.
- **A watch lives at most 330 s from its request** (`WATCH_LIFETIME`, in place of the 330 s of
  silence), then is renewed, uncounted, from the last `resourceVersion`; a silent watch is now
  renewed at 330 s, not restarted. The 280 s of a renewal count from the request too, so an
  answer read late no longer turns the server's end into a restart.
- **The list after a wait for `404` or `403` is not `Relisted`,** so the relists counter does not
  move while the resource is not installed.
- **`SERVED_FIELD_BYTES` is 41,** `,"resourceVersion":""` being 21 bytes, and the sum 1,572,935.
- **A page's timeout:** a deadline is checked only when a poll finds the answer or the body
  pending, so a page buffered whole while the loop did not poll is read on the next poll; the
  follow-up above holds only for a page buffered in part.

Each new rule's test was checked by removing the rule: the test failed, and passed again once the
rule was put back.

0008 point 1 now says what happens to a dropped Incident (the loop is told and logs it; no
counter), the relist's two bounds, the cap of 500 pages and why kausa's own Incidents stay under
it (kausa's ADR 0028, point 4), the watch's 330 s, and what is `too-large`; its memory entry says
the totals leave out the frame being read, and names as not verified `limit` and `continue` on a
custom resource and whether an API server keeps an Incident nested past 64 levels. The reference
page, the metrics page, the README and SECURITY follow.

Not verified:

- how much of a page hyper buffers while the source is not polled;
- whether an API server stores and serves back an Incident nested deeper than 64 levels.

## The `Proposed` Event

Later the same day: the body of the Event that shows a proposal to a person, 0008 point 10, as
pure code in `src/remediation/event.rs` that nothing calls
([The `Proposed` Event](../reference/proposed-event.md)).

- **What was done:** `proposed_event` makes, from the body `record` returns and a time the caller
  passes, the body of one core `v1` Event about the target, or none; the note is one fixed text
  per action in a constant table, and an `inspect`'s ends with its fixed command, which the
  Remediation's reference page placed here. The tests write each action's body by hand, walk the
  decision core's random worlds and hand-built records at the schema's bounds, pin the text
  tables and compare them with the reference page, and fill the commands with the names that
  look most like shell or flags.
- **0008 point 10, edited in place** (it is `proposed`): "`regarding` the target" named the field
  of `events.k8s.io/v1`; it now names the core `v1` Event and `involvedObject`. It says that only
  a proposal gets an Event, and the cost.
- **0006:** no line changed, and it needed an appended update (the correction round below). Its
  point 8 lists what a person sees, which the record still carries for a `needs-human`; its
  point 11 already grants `create` on core Events only.

### Decisions

- **Only a proposal gets an Event**, by `Action::spends_budget`, the rule that already decides
  what counts in the budget. The cost: a person who watches only Events does not see a
  `needs-human`, the budget's included; it is in the Remediation.
- **A core `v1` Event with `eventTime` unset,** so the legacy validation applies and asks for no
  reporting controller or instance, as kurita's permission (`create` on core Events) allows.
- **The name is the record's with `.proposed`,** at most 43 characters, one per record. Anyone who
  can create Events can take that name first; kurita's create then gets `409` and the record is
  unaffected.
- **The note is bounded at 1024 bytes,** `events.k8s.io`'s limit, though the core create does not
  apply it, and is never cut: the longest, `inspect{node}` at the schema's maxima, is 873.
- **No Event for an `inspect` pair the decision core does not make,** which the schema admits for
  every `what` but `node`: no command was written for those pairs.

### Follow-ups

- The chart's kind test: create each action's Event with kurita's service account, check `201`,
  the `409` of a second create, `kubectl describe` of the target and `kubectl get events`; run
  each command as the reference page's "Not verified" says.

### The correction round

A review of the part found the following; each is fixed on the same branch.

- **The `ci` image could not compile the tests:** two tests read
  `docs/adr/0006-security-model-and-action-catalog.md` and `docs/reference/proposed-event.md`,
  which `.dockerignore`, an allowlist, left out. It now lets exactly those two through, and
  [Develop](../how-to/develop.md) says that any file a test reads must be listed there.
- **An `inspect` that `record`'s own rules refuse got an Event:** an `inspect.object` of the
  target's kind and name with another UID, which `agree` refuses as `TargetDiffers` and the
  schema does not. The note would have named one UID and `involvedObject` carried the other. It
  now gets none. The other rules of `agree` and `record` were checked: each is repeated by the
  Event's parse, or the Event does not use the value it checks.
- **Guards with no test:** the `deployment` guard, the order and duplicates of `differs`, the cap
  on `pods` and each Pod's parse, `from` other than `Never`, the parses of `proposedAt`, of
  `incident.uid` and of each name, and the refusal of a `reason` on a proposal each got a test
  that fails without the guard. The reference page's example notes, its "Longest" figures and
  its body are now compared with what the code gives, and the random worlds check that the
  decision core reaches each of the seven `inspect` pairs and no other.
- **What `proposed_event` takes is explicit:** the body kurita sent, not a Remediation read back
  from the API server, which gets no Event; a test pins it.
- **0008, edited in place:** point 10 states the exception of an `inspect` pair with no command;
  the trust statement adds what a writer of Events can do with a forged command and what bounds
  it, and no longer says a `needs-human` stays in the Event.
- **0006 gets an appended update:** the sentence "0006: unchanged" above, as it stood before
  this round, was wrong. Its update of 2026-11-24 reads as an Event per record, and its
  `inspect` row says the command is fixed per `what`; an appended update says only a proposal
  gets an Event and that the command is fixed per pair of `what` and object kind, filled with
  values the schema validated. No existing line changed.
- **The reference page:** it says per command whether it checks the UID, and what a reader does
  when it does not; it drops `D010` from `pod-events`, which that row never proposes; it says who
  can write Remediations as 0008 does.

### The second correction round

The review of the pull request found the following; each is fixed on the same branch.

- **The two `previous-logs` commands stopped at the first container that gives an error.** Read
  in kubectl v1.34.0 (`logs.go`, `logsforobject.go`): with `--all-containers` the requests are
  consumed in an undefined order, one after another, and the first that fails ends the command
  unless `--ignore-errors` is set. Both commands now carry it, so a container with nothing to show
  prints a line starting with `error:` and the others' logs follow. The longest note is still
  873 bytes (`node`), so nothing about the note's limit changed.
- **`SECURITY.md`'s status paragraph did not list the Event's body.** It does now. Its point 9
  said an Event can be forged but not that one can look like kurita's with any command, so it
  says that and points to the reference page.
- **The reference page stated a chart's rule in the present tense,** and no chart is in the
  repository. It now cites what 0008's point 7 decides.

### Not verified

- The `ci` image was not built here; `.dockerignore` was checked by applying its patterns to the
  tracked files and comparing the result with every file the code and the tests read.
- Nothing ran against an API server.
- The Kubernetes sources cited were read, not run.
- The behaviour of `--ignore-errors` on the two `previous-logs` commands was read in kubectl's
  source, not run against a cluster. Test: in kind, a Pod with an init container and a
  crash-looping main container.

## The Helm chart

Written on its own branch, `feat/v0.1-chart`, beside the wiring; this section was its own page
until the chart was merged on 2026-11-28 ([2026-11-28](2026-11-28-the-loop.md#chart-merged)). It
says what was true on 2026-11-25, when the binary had no `run` command.

### The Helm chart: Request

Write kurita's Helm chart for v0.1 and a render test that pins its objects, its permissions and
its arguments, with no cluster.

### The Helm chart: What was done

- **The chart**, `charts/kurita` ([Helm chart](../reference/helm-chart.md)): the Remediation
  CustomResourceDefinition with the schema file as it is and the `status` subresource declared,
  its reader ClusterRole aggregated to `view`, the Lease and its Role, the ServiceAccount, the
  rules of 0006 point 11 and 0008 point 7 in either `rbac.scope` from one helper, the Deployment,
  a metrics Service, a PodDisruptionBudget with two replicas and an optional NetworkPolicy.
  Every value is checked when the chart renders, and a missing or `null` map takes its default
  with no nil-pointer error. The chart is not installable: its Deployment runs `kurita run`, which
  the binary does not have yet, and no image is published.
- **The render test**, `tests/chart/render.sh`, with helm and jq only: the matrix of both scopes,
  one and two replicas, the NetworkPolicy on and off and extra markers; the exact objects, rules,
  bindings, arguments, environment and security settings of each render; the Never list; the
  schema compared with its file, keys sorted; `NOTES.txt`; every refusal with its message; and
  hostile values refused or rendered inert. Adding a rule, adding a verb and changing an argument
  each make it fail.
- **CI**: the `ci` target installs helm 3.16.1 (pinned by checksum) and jq, and runs
  `helm lint --strict` in both scopes and the render test, before any crate code runs.
- **Docs**: the chart's reference page; [Set up a development environment and run the
  checks](../how-to/develop.md), AGENTS.md, ARCHITECTURE.md, SECURITY.md and the index no longer
  say there is no chart.

### The Helm chart: Decisions

No ADR: the chart applies 0006 and 0008, and each reading below is where they say nothing.

- The CustomResourceDefinition declares the `status` subresource, and nothing is granted on
  `remediations/status`; the reader role does not name it.
- The CustomResourceDefinition is always rendered, with no `helm.sh/resource-policy: keep`: an
  uninstall deletes every Remediation, as the reference page warns.
- The Lease and its Role are rendered with one replica too, so `--leader-lease` is always passed.
- `rbac.namespaces` takes at most 32 namespaces; `remediations.days` is 1 to 65535, the range of
  the binary's type; extra markers follow the binary's key rule and none may repeat.
- The NetworkPolicy uses kausa's three values (`enabled`, `apiServer`, `metricsFrom`) and kausa's
  checks. Its egress is the API server only, with no DNS rule (see the review below).
- The metrics Service is always rendered, with no value to turn it off.
- The Pod has no `fsGroup`: kurita writes no volume.
- helm 3.16.1 in the CI image, not kausa's 4.3.1, because the render test was run with 3.16.1.

### The Helm chart: Follow-ups

- `kurita run`, with the arguments the chart passes; until then the chart is not installable.
- The test in kind that 0008 point 7 asks of the chart (`kubectl auth can-i` for each rule and
  each Never, and for `view`, `edit` and `admin`), and an install under the restricted Pod
  Security Standard: both need a cluster and the `run` command.
- The resource requests and limits are placeholders until kurita runs and is measured.
- The `ci` target with the chart's steps runs for the first time in CI.

### The Helm chart: Review

Three readers reviewed the branch; one round of corrections followed, as new commits.

**On the commits.** Three subjects carry no scope: `f6b6a6d` ("docs: add the Helm chart's
reference"), `7885e40` ("docs: record the Helm chart in the project docs") and `35963c0` ("ci:
lint and render the chart in the ci image"). `f6b6a6d` also edited `docs/how-to/develop.md`, a
shared file, outside the commit that holds the other shared docs. History is not rewritten; this
records both.

**Findings and what changed:**

- **Extra markers had no count.** The binary refuses a 17th `--gitops-marker`; the chart passed
  any number, so 17 rendered and the Pod would exit 2. The chart now refuses more than 16. Every
  other argument was checked again against the binary's parser and agrees: at most 32 namespaces,
  each an RFC 1123 label; `days` 1 to 65535 (the chart also refuses a leading zero, which the
  binary takes); the marker key's grammar with no repeat; the Lease as `NS/NAME`; the metrics
  address.
- **The aggregation and the ServiceAccount were not guarded.** An `aggregationRule`, or an
  `aggregate-to-*` label on the wrong role, left the test green, and so did a `secrets:` field
  added to the ServiceAccount. The test now refuses any `aggregationRule`, any
  `rbac.authorization.k8s.io/` label outside the reader (which carries `aggregate-to-view` alone),
  and pins the ServiceAccount's keys.
- **Values that reached an object unchecked:** a `serviceAccount.name` that is not a string, an
  `image.tag` that YAML reads as a number (`1.10` rendered `:1.1`), and `resources: null`. Each
  is now refused with a message; the name is quoted wherever it renders. Namespaces that YAML
  reads as other types (`123`, `true`, `on`) are now rendered in a test that checks they come out
  as strings, and the two length bounds (the tag's 128, the name's 253) are tested at the bound
  and one over.
- **The CIDR check took what is not a CIDR** (`999.999.999.999/99`, `:/999`). It is now a
  tighter pattern: IPv4 octets 0 to 255 with a prefix 0 to 32, IPv6 hex groups with a prefix 0 to
  128. The reference page says what it still does not catch.
- **The metrics Service's name could pass 63 characters** with a long release name. The full
  name is now cut at 55, so every suffix the chart appends fits; a 53-character release name is
  tested.
- **The NetworkPolicy's DNS rule is dropped.** It allowed port 53 to any destination, and kurita
  resolves no name: the client's in-cluster configuration takes the API server's address from the
  environment. The rule came from kausa, which has a name to resolve.
- **The documented `helm template` commands failed**, since helm 3.16.1 defaults to Kubernetes
  1.31 and the chart requires 1.32 or later; both pages now pass `--kube-version` and say why.
- **`remediations.days`** now says that the sweep at the cap and the one over 2,000 listed
  delete records younger than it, never younger than six hours (ADR 0008 point 8).
- **helm and jq** are now named among the tools to have and the tools bumped by hand.
- **The reference page's refusals table** now lists each refusal `kurita.validate` can give,
  checked against the template.
- Found while fixing: a `serviceAccount` that is not a map gave a template error instead of the
  chart's message, because its template renders before the checks run; it is now guarded.
  `resources: {}` does not clear the defaults (helm merges maps); the page says to set
  `requests` or `limits` to null instead. One commit of this round, `b4102cd`, went in with two
  of its own tests failing (the non-map `serviceAccount` above); `d34b306`, the next commit,
  fixes it.

**Not verified.** No install has run: there is no API server behind any of this. The admission
of the CustomResourceDefinition (its schema and CEL rules) and of the NetworkPolicy by a real
API server is untested, as is the build of the image the Deployment names. A release name that
starts with a digit or holds a dot gives a Service name that is not a DNS-1035 label; the chart
does not refuse it, and whether the API server takes it is not checked.
