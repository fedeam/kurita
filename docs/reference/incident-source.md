# The Incident source

How kurita would read kausa's Incidents from the cluster, as of 2026-11-25: the two requests, the
bounds with their sources, the states of a stream, the events the loop gets, and the queue. The
design is [0008](../adr/0008-contract-with-kausa.md) points 1, 7 and 9, `proposed`, not accepted;
where this page and 0008 differ, 0008 holds. Each Incident read goes through the parse of
[Reading incidents](reading-incidents.md).

**Nothing runs any of this.** The code is a library, `src/source/`, that the binary does not call:
it lists and watches when a caller polls it, and nothing polls it yet. It counts nothing, logs
nothing and decides nothing about an Incident's age, the cap or a claimed name: it hands closed
events to the loop, which no release has before 0008 is accepted. Nothing here ran against an API
server: the tests feed a fake one, a function behind the Kubernetes client with no socket.

## The requests

Two, and no other: `list` and `watch` of `incidents` of `kausa.fedeam.com`, the two verbs of 0008
point 7, never `get`. Across namespaces the source has one stream; in listed namespaces, one per
namespace, at most 32 (`MAX_STREAMS`, the bound of `kurita run`'s namespaces). Each stream sends
one request at a time. Every path is built from `API_VERSION`, `PLURAL` (`incidents`) and checked
names; the queries are as kube 4.2 writes them, with the leading empty pair of the live reads'
hypothesis H4 ([Live reads](live-reads.md#hypotheses)). Each request is sent once and never
retried by the client: `Source::new` takes a `LiveClient`, which only `live_reads::client` builds,
with kube's retry layer off. A stream that fails waits before it sends again. The body of an answer
other than `200` is never read.

| Request | Verb and path | Timeout | Body read, and its cap | What each answer means |
|---|---|---|---|---|
| The list, cluster scope | `GET /apis/kausa.fedeam.com/v1alpha1/incidents?&limit=10[&continue=…]`, no `resourceVersion`, so a read of the latest state | 10 s a page, the answer and its body (`PAGE_TIMEOUT`) | A `200`'s, item by item: each item up to 4 MiB (`MAX_LINE_BYTES`), each of the list's own fields up to 16 KiB (`MAX_FIELD_BYTES`), the page up to 44 MiB read (`MAX_PAGE_BYTES`) | `200`, an `IncidentList` of `kausa.fedeam.com/v1alpha1` with at most 10 items: each item to the parse; with a `continue`, the next page at once; without, with the list's `resourceVersion`, the stream is ready and watches. `404`: not installed. `403`: forbidden. `410` on a `continue`: a new list after 5 s. Any other status (a first page's `410` included), a timeout, a reset, a page that is not that list, over its cap, with more than 10 items, an item that is not JSON or not of the stream's namespace, or a last page with no `resourceVersion`: failing, a new list after 60 s |
| The list, namespaced scope | The same under `/namespaces/<ns>/`, one stream per listed namespace | The same | The same | The same; an item of another namespace, or of none, fails the list |
| The watch | `GET …/incidents?&watch=true&timeoutSeconds=290&allowWatchBookmarks=true&resourceVersion=<rv>`, in the stream's scope, from the last `resourceVersion` read | 10 s for the answer (`HEAD_TIMEOUT`); then 330 s with no byte (`IDLE_LIMIT`) | A `200`'s, line by line, each line up to 4 MiB; a longer one skipped to its newline without being kept | `200`: the events below. `404`: not installed. `403`: forbidden. `410`: a new list after 5 s. Any other status, a timeout, a reset, a silence past the idle limit, or an end before 280 s or in the middle of a line: a restart (below). A clean end 280 s or more after the answer is the server's own end at `timeoutSeconds`: the next watch at once, not a restart |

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
| `MAX_INCIDENT_BYTES` | 1,572,864 bytes | The largest Incident the API server holds: etcd's default limit on one request (`--max-request-bytes`), as the record's requests bound a Remediation |
| `MAX_RESOURCE_VERSION_BYTES` | 20 | The decimal digits of a `u64`, the longest `resourceVersion` the source keeps and sends back; one of other bytes, or longer, is not one |
| `SERVED_FIELD_BYTES` | 41 | What the API server adds to a stored object when it serves it: `,"resourceVersion":""`, 21 bytes, and the 20 digits |
| `EVENT_WRAPPER_BYTES` | 30 | What a watch event adds around its object, its newline included: `{"type":"MODIFIED","object":`, 28 bytes, and `}` and `\n`; `MODIFIED` is the longest type |
| `MAX_LINE_BYTES` | 4 MiB | The live reads' cap on one object, `MAX_OBJECT_BYTES`. Any Incident the API server holds fits as a watch line or a list item: 1,572,864 + 41 + 30 = 1,572,935 bytes, under 4,194,304, checked when the crate compiles |
| `MAX_PAGE_BYTES` | 44 MiB | (10 + 1) × 4 MiB: ten items at the cap and one more for the list's own fields. It bounds the bytes read, not held: a page holds one item at a time |
| `MAX_FIELD_BYTES` | 16 KiB | The longest of the list's own fields kept to be checked (`kind`, `apiVersion`, `metadata`), whose `continue` is at most 4 KiB, the live reads' `MAX_CONTINUE_BYTES` |
| `PAGE_TIMEOUT`, `HEAD_TIMEOUT` | 10 s | The live reads' `REQUEST_TIMEOUT` |
| `WATCH_TIMEOUT_SECONDS` | 290 | kube's own default for a watch, under the 295 s that kube's `WatchParams` allows |
| `RENEWAL_AFTER` | 280 s | 290 s less 10 s for the time the answer took: a clean end after it is a renewal |
| `IDLE_LIMIT` | 330 s | 290 s and 40 s of slack: the server ends every watch within `timeoutSeconds`, so a watch with no byte for this long is a connection gone silent |
| `RETRY_INTERVAL` | 60 s | 0008 point 9's retry while the resource is not installed; also after `403` and after a failed list |
| `RESTART_WAIT` | 5 s | kurita's own: the wait before a restart of the watch, and before a list after `410` |
| `QUEUE_CAPACITY` | 1,000 | kausa's worst case between two of its sweeps, 1,000 Incidents (0008, "Costs, computed"), so that one list of them fits whole. 0008 does not bound the queue |
| `OVERFLOW_RELIST_INTERVAL` | 60 s | `RETRY_INTERVAL`: the shortest time between two relists forced by an overflow |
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
| Asked, any request | `404` | Not installed; a list after 60 s |
| Asked, any request | `403` | Forbidden; a list after 60 s |
| Asked, a list | `200` | Paging |
| Paging | A whole page with a `continue` | Asked, the next page, at once |
| Paging | A whole last page with a `resourceVersion` | Ready; asked, the watch, at once |
| Asked, a page after the first | `410`, a `continue` the server no longer knows | Waiting 5 s, then a list from the first page (`Relisted`) |
| Asked or paging, a list | Any other status, a timeout, a reset, a page that is not the list asked for | Failing; a list after 60 s (`Relisted`) |
| Asked, a watch | `200` | Watching |
| Watching | `ADDED` or `MODIFIED` of the stream's scope | Watching; the Incident to the parse, the `resourceVersion` moved |
| Watching | `DELETED` | Watching; the `resourceVersion` moved, nothing else |
| Watching | `BOOKMARK` with a valid `resourceVersion` | Watching; the `resourceVersion` moved |
| Watching | A line over the cap or over the heap budget | Watching; `Ignored` with `too-large` |
| Asked or watching, a watch | `410`, or an `ERROR` event with `code` 410 | Waiting 5 s, then a list (`Relisted`) |
| Asked or watching, a watch | Any other status or `ERROR`, an unknown type, a malformed line, an object of another namespace, a bookmark without a valid `resourceVersion`, a timeout, a reset, an end before 280 s or mid-line, the idle limit | Waiting 5 s, then a watch from the last `resourceVersion` (`Restarted`) |
| Asked or watching, a restarted watch that delivered no event | Any of the failures in the row above | Failing; a list after 60 s (`Relisted`) |
| Watching | A clean end 280 s or more after the answer | Asked, the next watch from the last `resourceVersion`, at once, not counted |
| Ready, after an overflow | The queue empty, 60 s or more after the last forced relist | A list at once, the watch in flight dropped (`Relisted`); a stream not ready keeps its own course |

A watch that delivered an event (an Incident, a deletion, a bookmark or a line too large) is no
longer a failed restart: its next failure restarts it again. Every retry waits, 5 s or 60 s, so no
stream sends in a loop.

## Events

`Source::next(take)` returns the next of:

| Event | When | What the loop does with it |
|---|---|---|
| `Incident(Parsed)` | An Incident read and parsed, the newest read of its name; only with `Take::All` | Decides it, after its own checks of age, cap and claim |
| `Ignored { reason, at }` | The parse refused one (`Ignore::Parse`, one of its six reasons), or it was too large to read (`Ignore::TooLarge`, with no `at`) | Counts `kurita_incidents_ignored_total{reason}` with `reason.metric()`, and logs it through `LogRate` with `at` when given |
| `Relisted` | A stream lists from its first page again: not its first list | Counts `kurita_watch_relists_total` |
| `Restarted` | A stream's watch restarts after one that failed: not a renewal | Counts `kurita_watch_restarts_total` |
| `Overflow` | A good Incident of a new name was dropped: the queue was full | Logs it; no metric of 0008 point 12 counts it |
| `State(State)` | The source's state changed: `Ready`, `NotInstalled`, `Forbidden` or `Failing` | Sets `kurita_incident_source_ready` to 1 for `Ready` and to 0 otherwise, and logs the change; for `NotInstalled`, the line of 0008 point 9 |

With `Take::NoIncident`, while a decision runs, the streams are still read into the queue and only
the other events come out. `at` is the namespace and name only when the parse read both as names.
The source keeps nothing of an Incident the parse refused.

## The queue

Accepted Incidents wait in one FIFO of at most 1,000, shared by the streams, one entry per
namespace and name: a newer read of a name already waiting replaces the waiting value in place and
keeps its turn. When the queue is full, an Incident of a new name is dropped and reported as
`Overflow`. Nothing is lost for good: once the queue is empty, and no sooner than 60 s after the
last forced relist, every ready stream lists again from its first page, and that list reads the
dropped Incident again, if it still exists. The loop's own checks (the claimed names, point 3)
make the second read of an Incident already decided cost no create.

One entry weighs at most 2,392 bytes: `size_of::<Parsed>()`, 432 bytes on a 64-bit target, and
1,960 bytes of text on the heap. A full queue: 1,000 × 2,392 = 2,392,000 bytes, about 2.28 MiB.
A test pins both figures.

## Memory

Computed from the code, not measured. A stream holds at most one line, or one item, of 4 MiB while
it is read, the frame being read, and one of the list's own fields of 16 KiB. A buffer that grew
past 64 KiB is dropped once its line is read, so between large lines a stream keeps at most
64 KiB. Each line or item becomes one JSON value under the live reads' heap budget of 8 MiB
(`MAX_VALUE_BYTES`), built and parsed one at a time, synchronously in one poll. With the queue:

- **Across namespaces,** one stream: 4 + 8 + 2.28, about 14.3 MiB at the worst moment.
- **In 32 namespaces:** 32 × 4 + 8 + 2.28, about 138.3 MiB, with every stream in the middle of a
  4 MiB line at once.

A frame's size is hyper's to bound, not the source's (not verified). The events waiting are
bounded too: a stream reads at most one line or item before its event is handed out.

## Cancel safety

The loop is to poll `next` in one `select!` beside a decision, and drop its future whenever
another branch wins. `next`'s future holds nothing: the request being sent, the body, the frame
and how much of it is read, the timer, every byte of a partial line or item, and every event not
yet handed out live in the `Source`. Dropping the future at any poll, between two frames, in the
middle of a line, between two pages or during a wait, loses nothing and sends nothing twice. The
source spawns no task.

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
its answer; one it closed sooner, or a connection that broke, is a restart from the last
`resourceVersion`. A relist follows only from `410`, when that version is gone, or from a restart
that fails before any event. The 10 s of a page's timeout run while the source is not polled, so a
decision that holds the loop past it fails that page and relists after 60 s.

## The client's timeouts

kube's client, as `live_reads::client` builds it from a `kube::Config`, connects within 30 s and
writes within 295 s, and has no read timeout (kube 4.2's defaults): it never cuts a long watch body.
The source bounds what the client does not: the answer to every request in 10 s, each page whole
in 10 s, and each watch by `timeoutSeconds` on the server and `IDLE_LIMIT` in the source. Its
retry layer is off, so a `429` or a `5xx` reaches the source, which waits.

## Readings taken

Where 0008 is silent:

- **A restart waits 5 s; one that fails before any event goes to failing** and a list after 60 s,
  so a broken watch never loops.
- **`410` on a `continue` or a watch lists after 5 s; on a first page it is a failure,** since a
  list with no `resourceVersion` asked for none.
- **A clean end at 280 s or later is a renewal,** neither a relist nor a restart, so bar 4 counts
  only failures.
- **An overflow forces a relist only once the queue is empty and at most once a minute,** and only
  on ready streams.
- **Hostile input:** a watch line that is not JSON, or an object of another namespace, restarts
  the watch; an item that is not JSON, or of another namespace, fails the whole list, which shows
  as failing, so a writer of such items can hold the source failing for as long as they stay.
- **A `resourceVersion` is digits only, at most 20,** as every API server kurita supports writes
  it; any other is not sent back.

## Not verified

- A real API server's watch: that bookmarks come with `allowWatchBookmarks`, that the server ends
  a watch at `timeoutSeconds` with a clean end, the body of the `ERROR` event of a `410`, how the
  API server treats a watcher that does not read, and that `limit` and `continue` page a list of a
  CustomResourceDefinition. These wait for the tests in kind.
- The empty query pair (`?&limit=10`, `?&watch=true`), the live reads' H4.
- The memory above, which is computed: in kind, a relist of Incidents with about 1.5 MiB of
  `metadata` each, with kurita's peak memory read.
- How large a frame hyper hands the source.
- Bar 4 of 0008: 1024 Incident creates in a row with no relist. More than 1,000 wait, and the
  overflow forces a relist that fails the bar, only if kurita decides them more slowly than they
  come; the loop's speed is not known yet.
