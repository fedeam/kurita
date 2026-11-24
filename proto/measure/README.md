# Decider measurement

Compares two deciders against the labeled cases in `tests/cases/`:

- **table**: the answer is the first entry of `candidates(hint, live)` from the decider module.
- **table + model**: when the table returns two or more candidates, a decision model picks one of
  them; with a single candidate the table's answer stands.

The decider never sees `label`, `also_acceptable`, `why` or `tags`.

## Run

```
python3 -I proto/measure/evaluate.py --cases tests/cases --decider proto/decider/table.py \
    [--model NAME --endpoint URL] [--out results.jsonl] [--repeat N] [--limit N]
```

`--endpoint` defaults to `http://127.0.0.1:11434`; the measurement used `http://127.0.0.1:21434`.

Python 3, standard library only. The model is called at `POST <endpoint>/v1/systemone` with one
`choice` question; the options are the candidates, named like `inspect:pod-events`,
`none:not-reproduced`, `rollout-undo`, each with a fixed one-sentence description. The `state` is
compact JSON of typed fields only (enums, numbers, booleans, conditions); object, Pod, container,
namespace and node names are removed, and identical Pods are collapsed into one entry with a count.
The exit code is 0 whenever the run completes; the script does not judge the numbers.

## Matching

An answer matches the label (or an alternative) when `action` and `params` are equal, except:
`differs` is compared as a set; `delete-evicted-pods` with `pods` compares the set of names, and
with `pods_from` requires exactly 20 distinct Pods, all from that list. A label match and an
alternative match are counted apart.

## Numbers

- **B1**: share of all cases whose answer matches the label, an alternative, or either.
- **B2**: among cases whose label does not act (`none`, `needs-human`, `inspect`), the share where
  the answer acts (any other action id).
- **Costly errors**: cases where the answer acts but neither the label nor any alternative does.
  Listed by id.
- **Per detection**: hits (label or alternative) over total.
- **Misses**: `expected -> got`; for the model, `[fell back to table]` marks a failed call.
- **Model detail**: cases where it had to choose; cases where it chose differently from the table,
  and how many of those scored higher (label > alternative > miss) or lower; latency p50, p95 and
  max over all calls; mean confidence; with `--repeat N`, cases whose choice changed between
  repetitions. HTTP errors and answers outside the options are counted, and the case keeps the
  table's answer.

`--out` writes one JSON line per case: id, detection, both answers and results, whether the label
and the answer act, candidate count, latency per call and the model's confidence.

## Matching levels

Every answer is graded at three levels; B1 and the JSONL carry all three.

- **strict**: the matching protocol above, to the letter.
- **normalized**: the same comparison after removing differences of form. An object reference given
  as `{"namespace", "name"}` (also inside lists) is compared by `name`; `owner` equals
  `owner_replicaset`; for `needs-human` only `reason` counts, with the answer's reason translated
  by `REASON_MAP` in `evaluate.py`. The map comes from the definitions in `tests/cases/README.md`
  (section Labels), not from measured results: `live-differs` -> `changed-since-detection`;
  `no-safe-action`, `precondition-failed`, `controller-owned` -> `outside-catalog`;
  `unreadable` -> `unconfirmable`. Other reasons (`budget`, `cooldown`, `not-opted-in`,
  `gitops-managed`, `policy-missing`) have no counterpart and stay as they are.
- **action**: only the action id agrees, and for `inspect` also `what`. Diagnostic only.

B2 and the costly errors depend only on whether the answer acts, so they do not change with the
level. The model's better/worse counts and the listed misses use `normalized`; each miss line says
whether it still agrees at the `action` level.
