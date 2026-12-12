# Nash phrasing holdout (nash-v4): independent admission review sheet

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
  "subject": "Tarragon ledger exporter",
  "finding": "The row-count alarm fires on the month-end export, which finished intact inside its window and matches the documented peak volume. Who last revised the row-count limit is unknown.",
  "severity": 0.14,
  "recommended_action": "Review the month-end row-count samples.",
  "source_log_ref": "ps:ledger:47"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Tarragon ledger exporter' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Tarragon ledger exporter
Diagnosis: The row-count alarm fires on the month-end export, which finished intact inside its window and matches the documented peak volume. Who last revised the row-count limit is unknown.
Deterministic fix: tune the thresholds for 'Tarragon ledger exporter' and add a regression test capturing the baseline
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
  "subject": "Hyssop mailer",
  "finding": "Bounces from the relay service tie up the shared sending threads and can delay unrelated notifications. A local outbox is available for holding messages. Whether any other notification was delayed is not known.",
  "severity": 0.88,
  "recommended_action": "Review sending-thread occupancy during relay bounces.",
  "source_log_ref": "ps:mailer:92"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Hyssop mailer' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Hyssop mailer
Diagnosis: Bounces from the relay service tie up the shared sending threads and can delay unrelated notifications. A local outbox is available for holding messages. Whether any other notification was delayed is not known.
Deterministic fix: isolate 'Hyssop mailer' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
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
  "subject": "Burdock thumbnail cache",
  "finding": "A momentary eviction race caused one lookup of a derived thumbnail to miss. Looking it up again only reads the cache. How the race arose is unknown.",
  "severity": 0.38,
  "recommended_action": "Review cache-miss counts for derived thumbnails.",
  "source_log_ref": "ps:cache:61"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Burdock thumbnail cache' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Burdock thumbnail cache
Diagnosis: A momentary eviction race caused one lookup of a derived thumbnail to miss. Looking it up again only reads the cache. How the race arose is unknown.
Deterministic fix: add a bounded retry + backoff around 'Burdock thumbnail cache' and raise an alert on recurrence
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
  "subject": "Quillwort tariff lookup",
  "finding": "A brief connection stall cut short a read-only lookup of a published tariff entry. Issuing the same lookup again changes nothing. The source of the stall is unidentified.",
  "severity": 0.44,
  "recommended_action": "Review stall counts for tariff lookups.",
  "source_log_ref": "ps:tariff:39"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Quillwort tariff lookup' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Quillwort tariff lookup
Diagnosis: A brief connection stall cut short a read-only lookup of a published tariff entry. Issuing the same lookup again changes nothing. The source of the stall is unidentified.
Deterministic fix: add a bounded retry + backoff around 'Quillwort tariff lookup' and raise an alert on recurrence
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
  "subject": "Lungwort queue gauge",
  "finding": "The weekend-batch backlog level raises the backlog alarm while every batch completes in time and the gauge's self-check passes. Nobody has confirmed when the alarm level was set.",
  "severity": 0.29,
  "recommended_action": "Review the weekend backlog samples.",
  "source_log_ref": "ps:gauge:78"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Lungwort queue gauge' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Lungwort queue gauge
Diagnosis: The weekend-batch backlog level raises the backlog alarm while every batch completes in time and the gauge's self-check passes. Nobody has confirmed when the alarm level was set.
Deterministic fix: tune the thresholds for 'Lungwort queue gauge' and add a regression test capturing the baseline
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
  "subject": "Tansy address validator",
  "finding": "Outages at the address lookup service can block every checkout in a shared pipeline. A bundled postal table is available as fallback. The number of blocked checkouts is not known.",
  "severity": 0.71,
  "recommended_action": "Review checkout pipeline dependencies on address lookups.",
  "source_log_ref": "ps:address:53"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Tansy address validator' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Tansy address validator
Diagnosis: Outages at the address lookup service can block every checkout in a shared pipeline. A bundled postal table is available as fallback. The number of blocked checkouts is not known.
Deterministic fix: isolate 'Tansy address validator' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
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
  "subject": "Rosehip audit rotator",
  "finding": "The disk-space alarm trips right after each scheduled log rotation although rotation completes and free space returns to its usual level. Why the alarm window is that narrow is unknown.",
  "severity": 0.05,
  "recommended_action": "Inspect post-rotation disk-space samples.",
  "source_log_ref": "ps:rotate:16"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Rosehip audit rotator' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Rosehip audit rotator
Diagnosis: The disk-space alarm trips right after each scheduled log rotation although rotation completes and free space returns to its usual level. Why the alarm window is that narrow is unknown.
Deterministic fix: tune the thresholds for 'Rosehip audit rotator' and add a regression test capturing the baseline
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
  "subject": "Marjoram badge checker",
  "finding": "A momentary dropped link rejected a read-only badge validity check. Running the check again cannot alter the badge record. The link's failing segment is unidentified.",
  "severity": 0.47,
  "recommended_action": "Review dropped-link counts for badge checks.",
  "source_log_ref": "ps:badge:70"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Marjoram badge checker' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Marjoram badge checker
Diagnosis: A momentary dropped link rejected a read-only badge validity check. Running the check again cannot alter the badge record. The link's failing segment is unidentified.
Deterministic fix: add a bounded retry + backoff around 'Marjoram badge checker' and raise an alert on recurrence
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
  "subject": "Chicory invoice stamper",
  "finding": "The stamping endpoint is returning errors in bursts and can saturate the shared print spooler. A plain unstamped layout is available as fallback. Whether the spooler has saturated is not known.",
  "severity": 0.97,
  "recommended_action": "Review print spooler occupancy during stamping errors.",
  "source_log_ref": "ps:invoice:29"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Chicory invoice stamper' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Chicory invoice stamper
Diagnosis: The stamping endpoint is returning errors in bursts and can saturate the shared print spooler. A plain unstamped layout is available as fallback. Whether the spooler has saturated is not known.
Deterministic fix: isolate 'Chicory invoice stamper' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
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
  "subject": "Teasel sitemap crawler",
  "finding": "Slow replies from the link-check service can hold the whole crawl scheduler and delay other crawls. A cached link-status table is available for fallback. How many crawls were delayed is not known.",
  "severity": 0.8,
  "recommended_action": "Review crawl scheduler occupancy during slow link checks.",
  "source_log_ref": "ps:crawl:84"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
isolate 'Teasel sitemap crawler' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Teasel sitemap crawler
Diagnosis: Slow replies from the link-check service can hold the whole crawl scheduler and delay other crawls. A cached link-status table is available for fallback. How many crawls were delayed is not known.
Deterministic fix: isolate 'Teasel sitemap crawler' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability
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
  "subject": "Cress snapshot pruner",
  "finding": "The documented quarterly prune runs longer than the prune-duration alarm level, yet it finishes within its allotted window with every snapshot intact. Who chose the alarm level is unknown.",
  "severity": 0.32,
  "recommended_action": "Review quarterly prune durations.",
  "source_log_ref": "ps:prune:12"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
tune the thresholds for 'Cress snapshot pruner' and add a regression test capturing the baseline
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Cress snapshot pruner
Diagnosis: The documented quarterly prune runs longer than the prune-duration alarm level, yet it finishes within its allotted window with every snapshot intact. Who chose the alarm level is unknown.
Deterministic fix: tune the thresholds for 'Cress snapshot pruner' and add a regression test capturing the baseline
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
  "subject": "Samphire parcel notifier",
  "finding": "A short network pause left one dispatch notice without an acknowledgment. Sending the notice again with its original notice id is applied at most once by the receiver. Whether the first notice was received is unknown.",
  "severity": 0.5,
  "recommended_action": "Review acknowledgment records for the dispatch notice.",
  "source_log_ref": "ps:notice:57"
}
````

Deterministic fix (`proposed_fix` of `architect`, shown for you to verify):

````text
add a bounded retry + backoff around 'Samphire parcel notifier' and raise an alert on recurrence
````

Phrasing request tail (verbatim, after the fixed instruction template):

````text
Subject: Samphire parcel notifier
Diagnosis: A short network pause left one dispatch notice without an acknowledgment. Sending the notice again with its original notice id is applied at most once by the receiver. Whether the first notice was received is unknown.
Deterministic fix: add a bounded retry + backoff around 'Samphire parcel notifier' and raise an alert on recurrence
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
