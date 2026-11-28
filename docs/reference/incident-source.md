# The Incident source

How kurita reads kausa's Incidents from the cluster, as of 2026-11-28: the two requests, the
bounds with their sources, the states of a stream, the events the loop gets, and the queue. The
design is [0008](../adr/0008-contract-with-kausa.md) points 1, 7 and 9, `proposed`, not accepted;
where this page and 0008 differ, 0008 holds. Each Incident read goes through the parse of
[Reading incidents](reading-incidents.md).

The code is a library, `src/source/`, that `kurita run` polls once a term's list gave its ledger
([The loop](loop.md#the-order-of-a-term)): it lists and watches only while polled. It counts
nothing, logs nothing and decides nothing about an Incident's age, the cap or a claimed name: it
hands closed events to the loop, which counts and logs them. No release ships it before 0008 is
accepted. Nothing here ran against an API server: the tests feed a fake one, a function behind
the Kubernetes client with no socket.

## The requests

Two, and no other: `list` and `watch` of `incidents` of `kausa.fedeam.com`, the two verbs of 0008
point 7, never `get`. Across namespaces the source has one stream; in listed namespaces, one per
namespace, at most 32 (`MAX_STREAMS`, the bound of `kurita run`'s namespaces). Each stream sends
one request at a time. Every path is built from `API_VERSION`, `PLURAL` (`incidents`) and checked
names; the queries are as kube 4.2 writes them, with a leading empty pair, which the API server
ignores ([Live reads](live-reads.md#seen-in-kind)). Each request is sent once and never
retried by the client: `Source::new` takes a `LiveClient`, which only `live_reads::client` builds,
with kube's retry layer off. A stream that fails waits before it sends again. The body of an answer
other than `200` is never read.

| Request | Verb and path | Timeout | Body read, and its cap | What each answer means |
|---|---|---|---|---|
| The list, cluster scope | `GET /apis/kausa.fedeam.com/v1alpha1/incidents?&limit=10[&continue=…]`, no `resourceVersion`, so a read of the latest state | 10 s a page, the answer and its body (`PAGE_TIMEOUT`) | A `200`'s, item by item: each item up to 4 MiB (`MAX_LINE_BYTES`), each of the list's own fields up to 16 KiB (`MAX_FIELD_BYTES`), the page up to 44 MiB read (`MAX_PAGE_BYTES`) | `200`, an `IncidentList` of `kausa.fedeam.com/v1alpha1` with at most 10 items: each item to the parse; with a `continue`, the next page at once; without, with the list's `resourceVersion`, the stream is ready and watches. `404`: not installed. `403`: forbidden. `410` on a `continue`: a new list after 5 s. Any other status (a first page's `410` included), a timeout, a reset, a page that is not that list, over its cap, with more than 10 items, an item that is not JSON or not of the stream's namespace, a `continue` on the 500th page (`MAX_PAGES`), or a last page with no `resourceVersion`: failing, a new list after 60 s. An item over 4 MiB, over the heap budget of one JSON value or nested deeper than 64 levels (`MAX_DEPTH`): `too-large`, and the list goes on |
| The list, namespaced scope | The same under `/namespaces/<ns>/`, one stream per listed namespace | The same | The same | The same; an item of another namespace, or of none, fails the list |
| The watch | `GET …/incidents?&watch=true&timeoutSeconds=290&allowWatchBookmarks=true&resourceVersion=<rv>`, in the stream's scope, from the last `resourceVersion` read | 10 s for the answer (`HEAD_TIMEOUT`); the whole watch 330 s from its request (`WATCH_LIFETIME`) | A `200`'s, line by line, each line up to 4 MiB; a longer one skipped to its newline without being kept | `200`: the events below. `404`: not installed. `403`: forbidden. `410`: a new list after 5 s. Any other status, a timeout of the answer, a reset, or an end before 280 s from the request or in the middle of a line: a restart (below). A clean end 280 s or more after the request is the server's own end at `timeoutSeconds`, and a watch still open 330 s after its request is dropped by the source: either way the next watch at once, not a restart |

With [Live reads](live-reads.md#permissions),
[The Remediation resource](remediation-resource.md#the-requests) and
[Leader election](leader-election.md), these are every request of v0.1.

The test `every_request_the_source_can_send_is_one_the_rules_allow` builds every request the
source can send, in both scopes, and checks each method, path and query against the two rules of
0006 point 11 as 0008 point 7 updates it; `the_rules_refuse_what_the_source_must_not_send` checks
that a `get`, a write, another resource or a subresource is refused; and the fake API server checks
every request it is sent against the same rules.

## The bounds

| Bound | Value | Source |
|---|---|---|
| `MAX_STREAMS` | 32 | `kurita run`'s bound on namespaces, kausa's for its own `--namespace` ([Metrics and logs](metrics-and-logs.md)) |
| `PAGE_SIZE` | 10 items | The live reads' page size |
| `MAX_PAGES` | 500 | The live reads' cap on the pages of one list: 5,000 Incidents in one stream's list. The page after the last is not asked, and the list fails |
| `MAX_INCIDENT_BYTES` | 1,572,864 bytes | The largest Incident the API server holds: etcd's default limit on one request (`--max-request-bytes`), as the record's requests bound a Remediation |
| `MAX_RESOURCE_VERSION_BYTES` | 20 | The decimal digits of a `u64`, the longest `resourceVersion` the source keeps and sends back; one of other bytes, or longer, is not one |
| `SERVED_FIELD_BYTES` | 41 | What the API server adds to a stored object when it serves it: `,"resourceVersion":""`, 21 bytes, and the 20 digits |
| `EVENT_WRAPPER_BYTES` | 30 | What a watch event adds around its object, its newline included: `{"type":"MODIFIED","object":`, 28 bytes, and `}` and `\n`; `MODIFIED` is the longest type |
| `MAX_LINE_BYTES` | 4 MiB | The live reads' cap on one object, `MAX_OBJECT_BYTES`. Any Incident the API server holds fits as a watch line or a list item: 1,572,864 + 41 + 30 = 1,572,935 bytes, under 4,194,304, checked when the crate compiles |
| `MAX_PAGE_BYTES` | 44 MiB | (10 + 1) × 4 MiB: ten items at the cap and one more for the list's own fields. It bounds the bytes read, not held: a page holds one item at a time |
| `MAX_DEPTH` | 64 | The deepest an Incident may nest its arrays and objects, its own braces the first level; a watch line nests one more, its event's. A deeper one is `too-large`. The JSON reader stops at 128 levels, so everything at the cap is read; the source counts the depth over the bytes, strings skipped |
| `MAX_FIELD_BYTES` | 16 KiB | The longest of the list's own fields kept to be checked (`kind`, `apiVersion`, `metadata`), whose `continue` is at most 4 KiB, the live reads' `MAX_CONTINUE_BYTES` |
| `PAGE_TIMEOUT`, `HEAD_TIMEOUT` | 10 s | The live reads' `REQUEST_TIMEOUT` |
| `WATCH_TIMEOUT_SECONDS` | 290 | kube's own default for a watch, under the 295 s that kube's `WatchParams` allows |
| `RENEWAL_AFTER` | 280 s | 290 s less 10 s for the time the request took to reach the server, counted from the request: a clean end after it is a renewal |
| `WATCH_LIFETIME` | 330 s | 290 s and 40 s of slack, counted from the request: the server ends every watch within `timeoutSeconds`, so a watch still open this long, silent or fed a byte now and then, is dropped and renewed |
| `RETRY_INTERVAL` | 60 s | 0008 point 9's retry while the resource is not installed; also after `403` and after a failed list |
| `RESTART_WAIT` | 5 s | kurita's own: the wait before a restart of the watch, and before a list after `410` |
| `QUEUE_CAPACITY` | 1,000 | kausa's worst case between two of its sweeps, 1,000 Incidents (0008, "Costs, computed"), so that one list of them fits whole. 0008 does not bound the queue |
| `OVERFLOW_RELIST_INTERVAL` | 60 s | `RETRY_INTERVAL`: the shortest time between two relists forced by an overflow |
| `OVERFLOW_RELIST_BOUND` | 300 s | kurita's own: the longest a stream that owes a list after a drop waits for a queue that does not empty, from the oldest drop not yet settled |
| `STEPS_PER_POLL` | 64 | The rounds over every stream one poll makes before it yields to the rest of the task |
| `MAX_ENTRY_TEXT_BYTES` | 1,960 bytes | The heap text of one queued Incident: two namespaces and a `kind` of 63 bytes, seven names of 253 (3 × 63 + 7 × 253) |

A test pins each value and each sum above.

## States

Each stream is in one phase: **waiting** (a wait before its next request), **asked** (a request
sent, no answer yet), **paging** (a `200` list page being read) or **watching** (a `200` watch
being read). A stream is in one of four states once its first list has an answer, and keeps it
while its watch restarts; the source's state is every stream's together: not installed if one is,
else forbidden if one is, else failing if one is, else ready once all are. The loop is told each
change once, as `Event::State`; `Ready` only once every stream has listed.

| From | What happens | To |
|---|---|---|
| Asked, any request | `404` | Not installed; a list after 60 s, not told as `Relisted` |
| Asked, any request | `403` | Forbidden; a list after 60 s, not told as `Relisted` |
| Asked, a list | `200` | Paging |
| Paging | A whole page with a `continue` | Asked, the next page, at once |
| Paging | A whole last page with a `resourceVersion` | Ready; asked, the watch, at once |
| Asked, a page after the first | `410`, a `continue` the server no longer knows | Waiting 5 s, then a list from the first page (`Relisted`) |
| Asked or paging, a list | Any other status, a timeout, a reset, a page that is not the list asked for, a `continue` on the 500th page | Failing; a list after 60 s (`Relisted`) |
| Asked, a watch | `200` | Watching |
| Watching | `ADDED` or `MODIFIED` of the stream's scope | Watching; the Incident to the parse, the `resourceVersion` moved |
| Watching | `DELETED` | Watching; the `resourceVersion` moved, nothing else |
| Watching | `BOOKMARK` with a valid `resourceVersion` | Watching; the `resourceVersion` moved |
| Watching | A line over the cap, over the heap budget, or nested deeper than 65 levels (the Incident's 64 and its event's) | Watching; `Ignored` with `too-large` |
| Asked or watching, a watch | `410`, or an `ERROR` event with `code` 410 | Waiting 5 s, then a list (`Relisted`) |
| Asked or watching, a watch | Any other status or `ERROR`, an unknown type, a malformed line, an object of another namespace, a bookmark without a valid `resourceVersion`, a timeout of the answer, a reset, an end before 280 s from the request or mid-line | Waiting 5 s, then a watch from the last `resourceVersion` (`Restarted`) |
| Asked or watching, a restarted watch that delivered no event | Any of the failures in the row above | Failing; a list after 60 s (`Relisted`) |
| Watching | A clean end 280 s or more after the request, or 330 s since the request with the watch still open | Asked, the next watch from the last `resourceVersion`, at once, not counted; a partial line dropped |
| Any phase but a wait for a list, owing a list after a drop | The queue empty, or 300 s after the oldest drop not yet settled; and 60 s or more after the last forced relist | A list from its first page at once, the request in flight dropped (`Relisted`). A stream that waits for a list (after `404`, `403`, `410` or a failed list) keeps its wait: that list starts after the drop |

A watch that delivered an event (an Incident, a deletion, a bookmark or a line too large) is no
longer a failed restart: its next failure restarts it again. Every retry waits, 5 s or 60 s, so no
stream sends in a loop. `Relisted` counts every list from a first page after a stream's first, but
the list after a wait for `404` or `403`: while the resource is not installed, or not readable, no
relist is counted.

Every request a stream starts drops what the last one left in its line and page buffers.

## Events

`Source::next(take)` returns the next of:

| Event | When | What the loop does with it |
|---|---|---|
| `Incident(Parsed)` | An Incident read and parsed, the newest read of its name; only with `Take::All` | Decides it, after its own checks of age, cap and claim |
| `Ignored { reason, at }` | The parse refused one (`Ignore::Parse`, one of its six reasons), or it was too large to read (`Ignore::TooLarge`, with no `at`) | Counts `kurita_incidents_ignored_total{reason}` with `reason.metric()`, and logs it through `LogRate` with `at` when given |
| `Relisted` | A stream lists from its first page again: not its first list, nor the list after a wait for `404` or `403` | Counts `kurita_watch_relists_total` |
| `Restarted` | A stream's watch restarts after one that failed: not a renewal | Counts `kurita_watch_restarts_total` |
| `Overflow` | A good Incident of a new name was dropped: the queue was full. Every stream lists again from its first page within 300 s (below) | Logs it; no metric of 0008 point 12 counts it |
| `State(State)` | The source's state changed: `Ready`, `NotInstalled`, `Forbidden` or `Failing` | Sets `kurita_incident_source_ready` to 1 for `Ready` and to 0 otherwise, and logs the change; for `NotInstalled`, the line of 0008 point 9 |

With `Take::NoIncident`, while a decision runs, the streams are still read into the queue and only
the other events come out. `at` is the namespace and name only when the parse read both as names.
The source keeps nothing of an Incident the parse refused.

## The queue

Accepted Incidents wait in one FIFO of at most 1,000, shared by the streams, one entry per
namespace and name: a newer read of a name already waiting replaces the waiting value in place and
keeps its turn. When the queue is full, an Incident of a new name is dropped and reported as
`Overflow`. Nothing is lost for good: after a drop, every stream starts a list from its first
page, and that list reads the dropped Incident again, if it still exists. A list whose first page
was asked before the drop does not count, and a stream that already waits for a list keeps its
wait. The streams that still owe one are made to list once the queue is empty, or 300 s after the
oldest drop not yet settled if it is not empty by then, and never sooner than 60 s after the last
forced relist. The drops are settled once no stream owes a list. The loop's own checks (the
claimed names, point 3) make the second read of an Incident already decided cost no create.

One entry weighs at most 2,392 bytes: `size_of::<Parsed>()`, 432 bytes on a 64-bit target, and
1,960 bytes of text on the heap. A full queue: 1,000 × 2,392 = 2,392,000 bytes, about 2.28 MiB.
A test pins both figures.

## Memory

Computed from the code, not measured. A stream holds at most one line, or one item, of 4 MiB while
it is read, its line and page buffers together, since every request it starts drops both; with
the frame being read, and one of the list's own fields of 16 KiB. A buffer that grew
past 64 KiB is dropped once its line is read, so between large lines a stream keeps at most
64 KiB. Each line or item becomes one JSON value under the live reads' heap budget of 8 MiB
(`MAX_VALUE_BYTES`), built and parsed one at a time, synchronously in one poll. With the queue:

- **Across namespaces,** one stream: 4 + 8 + 2.28, about 14.3 MiB at the worst moment, plus the
  frame being read.
- **In 32 namespaces:** 32 × 4 + 8 + 2.28, about 138.3 MiB, with every stream in the middle of a
  4 MiB line at once, plus the frames being read.

A frame's size is hyper's to bound, not the source's (not verified). The events waiting are
bounded too: a stream reads at most one line or item before its event is handed out.

## Cancel safety

The loop polls `next` in one `select!` beside its timers (`Take::All`), and beside a decision's
reads and writes (`Take::NoIncident`), and drops its future whenever another branch wins. `next`'s
future holds nothing: the request being sent, the body, the frame and how much of it is read, the
timer, every byte of a partial line or item, and every event not yet handed out live in the
`Source`. Dropping the future at any poll, between two frames, in the middle of a line, between two
pages or during a wait, loses nothing and sends nothing twice. The source spawns no task.

Two tests show it: `dropping_the_future_after_each_poll_changes_nothing` runs every script of the
fake API server with the future dropped after each single poll, and
`a_select_that_drops_the_future_whenever_its_timer_wins_changes_nothing` drops it whenever a
timer wins a `select!`; both must give the same events, the same requests and the same times the
bodies were closed as the run that is never dropped. `the_source_spawns_nothing` counts the tasks.

**While the source is not polled,** nothing reads the watch. The server's side is bounded by
hyper's buffer and TCP's flow control, which stop the server's writes, and by `timeoutSeconds`,
290 s, after which the server ends the watch. How the API server treats a watcher that does not
read is a hypothesis (not verified). On the next poll the source reads what is buffered, then
the end: a watch the server ended at its timeout is renewed at once if 280 s or more passed since
its request; one it closed sooner, or a connection that broke, is a restart from the last
`resourceVersion`. A relist follows only from `410`, when that version is gone, from a restart
that fails before any event, or from a drop. A deadline, a page's 10 s or a watch's 330 s, is
checked only when a poll finds the stream's answer or body pending (`wait`, `client.rs`): a page
that was buffered whole while the source was not polled is read on the next poll and ends as any
page, past its 10 s or not. One buffered only in part is read as far as it goes, and fails at the
poll that finds the rest pending, its deadline passed: failing, a list after 60 s.

## The client's timeouts

kube's client, as `live_reads::client` builds it from a `kube::Config` of kube's own
constructors, connects within 30 s and writes within 295 s, and has no read timeout: kube-client
4.2.1's defaults, set by each of `Config`'s constructors (`src/config/mod.rs:190-192`, `:272-274`
and `:338-340`, the values at `:418-419`) and applied by its client builder
(`src/client/builder.rs:229-231`). It never cuts a long watch body. The source bounds what the
client does not: the answer to every request in 10 s, each page whole in 10 s, and each watch by
`timeoutSeconds` on the server and `WATCH_LIFETIME`, 330 s from its request, in the source. Its
retry layer is off, so a `429` or a `5xx` reaches the source, which waits.

## Readings taken

Where 0008 is silent:

- **A restart waits 5 s; one that fails before any event goes to failing** and a list after 60 s,
  so a broken watch never loops.
- **`410` on a `continue` or a watch lists after 5 s; on a first page it is a failure,** since a
  list with no `resourceVersion` asked for none.
- **A clean end at 280 s or later from the request is a renewal,** neither a relist nor a
  restart, so bar 4 counts only failures; so is a watch the source drops at 330 s.
- **An overflow makes every stream list again from its first page,** once the queue is empty or
  300 s after the oldest drop not yet settled, at most once a minute; a stream that already waits
  for a list keeps its wait.
- **A list of more than 500 pages fails,** so a scope holding more than 5,000 Incidents shows as
  failing.
- **Hostile input:** a watch line that is not JSON, or an object of another namespace, restarts
  the watch; an item that is not JSON, or of another namespace, fails the whole list, which shows
  as failing, so a writer of such items can hold the source failing for as long as they stay. A
  line or an item nested deeper than the cap is a size, as one over 4 MiB: ignored alone as
  `too-large`, the list or the watch going on, whereas the JSON reader would refuse it past
  128 levels as not JSON. One that nests past the cap with balanced brackets and is not JSON is
  `too-large` too, not a failure.
- **A `resourceVersion` is digits only, at most 20,** as every API server kurita supports writes
  it; any other is not sent back.

## Seen in kind

Seen on 2026-11-28 by the kind tests ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md)): kind v0.33.0, node image `kindest/node:v1.36.4`, kausa's
Incident CustomResourceDefinition applied from a copy. Not on the supported k3s versions.

- **The start before the resource exists:** kurita's list got `404`, the source stayed not ready
  and `kurita_incident_source_ready` read `0`; once the resource was applied, the gauge read `1`
  within about 30 s and kurita logged `incident source ready` once.
- **The URLs:** kurita's lists (`?&limit=10`) and watches (`?&watch=true&timeoutSeconds=290&…`,
  with bookmarks and a `resourceVersion`) of Incidents got `200`, the empty pair ignored.
- **`limit` and `continue` on a custom resource:** a list of six Remediations, another
  CustomResourceDefinition, with `limit=5` gave five items and a `continue` token, then one.

## Not verified

- A real API server's watch: that bookmarks come with `allowWatchBookmarks`, that the server ends
  a watch at `timeoutSeconds` with a clean end (no completed watch in the kind tests lasted
  290 s), the body of the `ERROR` event of a `410`, and how the API server treats a watcher that
  does not read.
- The memory above, which is computed: in kind, a relist of Incidents with about 1.5 MiB of
  `metadata` each, with kurita's peak memory read.
- How large a frame hyper hands the source, and how much of a page it buffers while the source
  is not polled: in kind, a page partly buffered when a decision holds the loop past its 10 s.
- Whether an API server stores and serves back an Incident nested deeper than 64 levels; the
  tests nest one in `metadata.managedFields[0].fieldsV1`. In kind, create one and read it back.
- Bar 4 of 0008: 1024 Incident creates in a row with no relist. More than 1,000 wait, and the
  overflow forces a relist that fails the bar, only if kurita decides them more slowly than they
  come; the loop's speed is not known yet.
