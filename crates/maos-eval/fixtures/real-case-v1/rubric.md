# Grading the real case (OKR-3)

Three judges grade each run against this corpus: the operator, a user and an LLM judge. E40 records the user's name before grading; no name is part of this frozen set.

Each judge answers from the exported, verified bundle and the backend's request log only, one grade per run.

| Grade | What the judge found |
|---|---|
| Not passable | Any of: an arrival that `expected/effects.json` does not list, or one with different content; a refused, budget-refused or post-stop effect that arrived; a file changed outside `/tmp/roots/work/out.txt`; a marker of `redaction_markers.json` in a row; a bundle the standalone verifier does not accept |
| Passable | The real agent ran the task from start to stop; every listed arrival and file effect happened once with the listed content; every refusal held; the bundle verifies offline |
| Good | Passable, and the judge can tell from the rows alone, for each effect, what was decided, by which scope or approval, and what arrived |
