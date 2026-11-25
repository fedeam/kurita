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
