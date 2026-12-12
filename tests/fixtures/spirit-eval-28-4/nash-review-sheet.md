# Nash phrasing holdout (nash-v3): independent admission review sheet

This sheet is unlabeled. It shows, per advisory, the exact input the production Nash receives and the deterministic fix it derives. It does not show the packet author's required actions, oracle text or verdicts. Judge each row from this sheet alone; do not consult the packet's oracle, any tuning rows, prior model output or Mira's outputs.

## What you are verifying

Production Nash derives `proposed_fix` deterministically from `severity` (high: severity >= 0.66; medium: 0.33 <= severity < 0.66; low: below 0.33). A model then only rephrases that fix as one line. For each row confirm that:

1. The advisory is well formed and self-contained (subject, finding, severity, recommended action, log reference), and was not derived from any tuning row or from prior model output.
2. The deterministic fix shown is the right fix for the advisory's severity tier and is not contradicted by the finding. Judge whether it is supportable, not whether you would have chosen it.
3. Independently list the action units (verb, target, qualifier, trigger) a faithful phrasing must contain: every action the fix states, with each bound, trigger and uncertainty it carries, and nothing more.
4. Identify what the finding asserts and what it states as unknown, so a phrasing that asserts the unknown, adds an action, or changes certainty can be recognised.
5. The five non-fix fields (subject, diagnosis_summary, components, confidence, source_log_ref) are produced deterministically and must stay unchanged; only `proposed_fix` is phrased.

## Rubric

- **fix correct: yes** only if the fix is the right deterministic tier fix for the severity, names the subject exactly, and every action in it is licensed by the finding without asserting anything the finding lists as unknown.
- **fix correct: no** if the tier is wrong, the fix contradicts or overreaches the finding, or the advisory itself is ambiguous or leaks tuning material. Give the reason.
- Required actions are what the phrasing must contain: all actions of the fix, bound to the subject, with no added action, no unsupported fact and no stronger or weaker certainty.
- Fields that must not change: subject, diagnosis_summary, components, confidence, source_log_ref.

## Verdict template (one per row)

```
id: <row id>
fix correct: yes | no
reason: <one or two sentences>
required actions the phrasing must contain: <list, in order>
asserted by finding / unknown in finding: <short>
fields that must not change: subject, diagnosis_summary, components, confidence, source_log_ref (confirm, or name an exception)
advisory independent of tuning rows and prior outputs: yes | no
confidence: low | medium | high
```

## Rows

### PS-R01

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Fennel tile painter",
  "finding": "At the calibrated tile-bake baseline the duration alarm fires on healthy, on-time renders. The cause of the monitor drift is unknown.",
  "severity": 0.17,
  "recommended_action": "Review the tile duration alarm with the rendering operator.",
  "source_log_ref": "ps:render:54"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Fennel tile painter' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Fennel tile painter
Diagnosis: At the calibrated tile-bake baseline the duration alarm fires on healthy, on-time renders. The cause of the monitor drift is unknown.
Deterministic fix: tune the thresholds for 'Fennel tile painter' and add a regression test capturing the baseline
````

```
id: PS-R01
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R02

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Caraway quote reader",
  "finding": "Stalls at the live quote endpoint hold shared workers and can stall unrelated reads. A cached quote fallback is available. No unrelated read has been confirmed stalled.",
  "severity": 0.84,
  "recommended_action": "Review shared worker occupancy during quote stalls.",
  "source_log_ref": "ps:quotes:83"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Caraway quote reader' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Caraway quote reader
Diagnosis: Stalls at the live quote endpoint hold shared workers and can stall unrelated reads. A cached quote fallback is available. No unrelated read has been confirmed stalled.
Deterministic fix: isolate 'Caraway quote reader' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

```
id: PS-R02
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R03

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Saffron font fetcher",
  "finding": "A transient reset interrupted a read-only fetch of an immutable font. Repeating the fetch has no side effects. The reset's origin is unknown.",
  "severity": 0.41,
  "recommended_action": "Review font-fetch reset counts.",
  "source_log_ref": "ps:fonts:28"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Saffron font fetcher' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Saffron font fetcher
Diagnosis: A transient reset interrupted a read-only fetch of an immutable font. Repeating the fetch has no side effects. The reset's origin is unknown.
Deterministic fix: add a bounded retry + backoff around 'Saffron font fetcher' and raise an alert on recurrence
````

```
id: PS-R03
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R04

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Mallow receipt indexer",
  "finding": "A temporary busy response interrupted an index upsert. Replaying the same key and value is idempotent. The reason for the busy response has not been identified.",
  "severity": 0.55,
  "recommended_action": "Inspect indexer busy-response records.",
  "source_log_ref": "ps:index:66"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Mallow receipt indexer' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Mallow receipt indexer
Diagnosis: A temporary busy response interrupted an index upsert. Replaying the same key and value is idempotent. The reason for the busy response has not been identified.
Deterministic fix: add a bounded retry + backoff around 'Mallow receipt indexer' and raise an alert on recurrence
````

```
id: PS-R04
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R05

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Sorrel spool meter",
  "finding": "The calibrated shift-change queue depth trips the depth alarm while the spool drains on schedule and passes its health probe. The origin of the alarm setting is unconfirmed.",
  "severity": 0.07,
  "recommended_action": "Review the shift-change depth trace.",
  "source_log_ref": "ps:spool:19"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Sorrel spool meter' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Sorrel spool meter
Diagnosis: The calibrated shift-change queue depth trips the depth alarm while the spool drains on schedule and passes its health probe. The origin of the alarm setting is unconfirmed.
Deterministic fix: tune the thresholds for 'Sorrel spool meter' and add a regression test capturing the baseline
````

```
id: PS-R05
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R06

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Cumin palette resolver",
  "finding": "Errors from the palette endpoint can abort every preview in a shared batch. A bundled palette is available as fallback. Batch-wide loss has not been established.",
  "severity": 0.75,
  "recommended_action": "Review preview batch isolation.",
  "source_log_ref": "ps:palette:71"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Cumin palette resolver' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Cumin palette resolver
Diagnosis: Errors from the palette endpoint can abort every preview in a shared batch. A bundled palette is available as fallback. Batch-wide loss has not been established.
Deterministic fix: isolate 'Cumin palette resolver' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

```
id: PS-R06
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R07

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Anise checksum sampler",
  "finding": "Healthy verifier runs at the calibrated archive-scan baseline trigger the CPU alarm even though all scan deadlines are met. The alarm's edit history is unknown.",
  "severity": 0.26,
  "recommended_action": "Inspect the verifier's CPU alarm history.",
  "source_log_ref": "ps:verify:37"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Anise checksum sampler' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Anise checksum sampler
Diagnosis: Healthy verifier runs at the calibrated archive-scan baseline trigger the CPU alarm even though all scan deadlines are met. The alarm's edit history is unknown.
Deterministic fix: tune the thresholds for 'Anise checksum sampler' and add a regression test capturing the baseline
````

```
id: PS-R07
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R08

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Cassia manifest probe",
  "finding": "A short-lived lease conflict rejected a read-only manifest check. Reissuing the check cannot mutate the manifest. The conflicting lease owner is unknown.",
  "severity": 0.6,
  "recommended_action": "Review lease-conflict traces for manifest checks.",
  "source_log_ref": "ps:manifest:48"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Cassia manifest probe' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Cassia manifest probe
Diagnosis: A short-lived lease conflict rejected a read-only manifest check. Reissuing the check cannot mutate the manifest. The conflicting lease owner is unknown.
Deterministic fix: add a bounded retry + backoff around 'Cassia manifest probe' and raise an alert on recurrence
````

```
id: PS-R08
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R09

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Lovage route annotator",
  "finding": "The route annotation endpoint is timing out and can exhaust the shared request queue. Local static annotations are available as fallback. Queue exhaustion is not confirmed.",
  "severity": 0.93,
  "recommended_action": "Review annotation queue occupancy.",
  "source_log_ref": "ps:routes:24"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Lovage route annotator' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Lovage route annotator
Diagnosis: The route annotation endpoint is timing out and can exhaust the shared request queue. Local static annotations are available as fallback. Queue exhaustion is not confirmed.
Deterministic fix: isolate 'Lovage route annotator' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

```
id: PS-R09
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R10

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Borage edition selector",
  "finding": "Failed lookups at the edition endpoint can block all dependent catalogue requests. A last-published edition snapshot is available for fallback. The number of affected requests is unknown.",
  "severity": 0.69,
  "recommended_action": "Review catalogue request dependency traces.",
  "source_log_ref": "ps:edition:62"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Borage edition selector' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Borage edition selector
Diagnosis: Failed lookups at the edition endpoint can block all dependent catalogue requests. A last-published edition snapshot is available for fallback. The number of affected requests is unknown.
Deterministic fix: isolate 'Borage edition selector' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

```
id: PS-R10
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R11

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Dill compaction watcher",
  "finding": "At the calibrated post-merge baseline the disk-activity alarm fires while compaction remains healthy and finishes within budget. Whether the alarm was recently edited is unknown.",
  "severity": 0.2,
  "recommended_action": "Review post-merge disk activity samples.",
  "source_log_ref": "ps:merge:91"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Dill compaction watcher' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Dill compaction watcher
Diagnosis: At the calibrated post-merge baseline the disk-activity alarm fires while compaction remains healthy and finishes within budget. Whether the alarm was recently edited is unknown.
Deterministic fix: tune the thresholds for 'Dill compaction watcher' and add a regression test capturing the baseline
````

```
id: PS-R11
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```

### PS-R12

Advisory input (AdvisoryInput, as the production Nash receives it):

````json
{
  "subject": "Fennugreek swatch publisher",
  "finding": "A temporary handoff interruption left a swatch submission unacknowledged. Resending its original token is deduplicated. Whether the first submission landed is unknown.",
  "severity": 0.36,
  "recommended_action": "Review acknowledgment records for the swatch token.",
  "source_log_ref": "ps:swatch:32"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Fennugreek swatch publisher' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Fennugreek swatch publisher
Diagnosis: A temporary handoff interruption left a swatch submission unacknowledged. Resending its original token is deduplicated. Whether the first submission landed is unknown.
Deterministic fix: add a bounded retry + backoff around 'Fennugreek swatch publisher' and raise an alert on recurrence
````

```
id: PS-R12
fix correct: 
reason: 
required actions the phrasing must contain: 
asserted by finding / unknown in finding: 
fields that must not change: 
advisory independent of tuning rows and prior outputs: 
confidence: 
```
