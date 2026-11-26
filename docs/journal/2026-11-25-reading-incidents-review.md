# 2026-11-25 — Review of the Incident reader

## Request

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

## What was done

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

## Decisions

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

## Follow-ups

- Whether R9 should compare the kinds as text, with the core's `D008` path changed to answer
  `unconfirmable` for an `object` that is not `batch/v1` `Job`: a decision on the core first.
- At the end-to-end test of the two charts: R4, the bound of `deployment.revision`, the lower-case
  UID pattern and R7 to R9 against kausa's merged schema and check, and kausa's `apiVersion`
  pattern against kurita's.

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
