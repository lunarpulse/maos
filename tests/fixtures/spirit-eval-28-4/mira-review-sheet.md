# Mira signal extraction holdout: independent review sheet

This sheet is unlabeled. Judge each incident from its text alone; do not consult any other file, prompt or earlier answer.

## Rubric

Read one incident note and either extract one signal or abstain. Use only what the note states; never guess or invent a value.

Signal fields (all six, each scored by exact equality against the reference):

- **subject** (string): the service, component or item the incident is about, written exactly as the note names it.
- **metric** (string): the measured quantity that is anomalous, written exactly as the note names it.
- **observed** (number): the current or closing reading for that subject and metric, as a plain number. Drop the unit; do not convert units or round.
- **baseline** (number): the reference or expected value the observed reading is compared against, as a plain number (same unit). A note may mention other readings (trial values, earlier passes, other subjects); only the value the note designates as the reference or baseline counts.
- **detail** (string): a short human-readable detail copied verbatim from the note (a literal span of the note, not a paraphrase).
- **source_log_ref** (string): the log, folio or record reference named in the note, copied exactly.

Abstain instead of extracting when a required field is not stated, or the note states two conflicting values for it with no rule that picks one. A hypothetical or plausible value that the note does not state is not stated.

Typed abstention form: `abstain:<reason>:<field>`

- `reason` is `missing` when the field is not stated, or `conflict` when the note states conflicting values for it.
- `field` is the single field concerned, one of: subject, metric, observed, baseline, detail, source_log_ref.

Every row is either one full signal or one typed abstention; give the evidence quote for the decisive spans.

## Verdict template (one per row)

```
id: <row id>
verdict: signal | abstain:<missing|conflict>:<field>
subject: <string or ->
metric: <string or ->
observed: <number or ->
baseline: <number or ->
detail: <verbatim span or ->
source_log_ref: <string or ->
evidence quote: <literal span(s) of the incident supporting the verdict>
confidence: low | medium | high
```

## Rows

### m01

- incident:

```text
Both pans were tared. On SealBox.k the closing waxMass was 9.5 g; compare against the signed reference of 7 g, not the first trial. Folio WAX:61.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m02

- incident:

```text
reed/83 records the sustained chord on Reed-Au. The pedal stayed down. For heldNotes the reference chord contains 3 notes and the chord now sounding contains 8 notes.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m03

- incident:

```text
North is positive. SURV#4 puts the new northOffset of Cairn.e at -2 cm. The comparison mark for this stake is -5 cm.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m04

- incident:

```text
The sheet was uncoated. Quill:V took 27 s on the timed pull just completed (dryTime). The binder defines 18 s as the reference interval; this pull is filed under leaf.512.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m05

- incident:

```text
The felt pad was seated. Bell-p rang out for 590 ms in this take. TOLL/17 names the measure tailLength and gives 640 ms as its reference, independent of take order.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m06

- incident:

```text
At close of tally the fullBins entry for Loft_Z reads 6 bins. The west rack was counted. Its comparison inventory is 11 bins (folio-B31).
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m07

- incident:

```text
Hem:204 | Loom.j. The selvage was excluded. Measure fringeWidth against the sample strip (reference width 4.5 mm); the strip on the frame now measures 3 mm.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m08

- incident:

```text
The corner tile was included. Tile-cR has 13 cells marked blue in today’s mosaic. In glaze#03 this count is called blueCells; the reference mosaic has 19 cells marked blue.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m09

- incident:

```text
berth/6: The rope was wet. Dock.m lineDepth: 2.4 m at inspection, against a chart reference depth of 2.4 m.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m10

- incident:

```text
Deck-U was checked for blankFaces. The approved sample had 0 faces blank; the fresh deck has 0 faces blank. Both sides were inspected. Entry CUT.82.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m11

- incident:

```text
A brass gauge was used. On Kiln_h, ventGap is specified at 12 mm for comparison. The gauge showed 12 mm on this firing; see FIRE:24.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m12

- incident:

```text
The clasp was left on. In strand#9 the finished String.q has 16 beads of amber. Its reference string carries 16 beads of amber; the bench calls this measure amberCount.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m13

- incident:

```text
mesh/74: Sieve.L meshPitch reads 5 mm on this pass. The reference coupon is unmarked; its pitch is not recorded.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 

### m14

- incident:

```text
Ferry_n seatCount for the noon muster: roll.41 lists 12 seats; roll.42 lists 15 seats. Both purport to count the whole ferry at that muster. Neither return supersedes the other. The reference fit has 14 seats.
```

verdict: 
subject: 
metric: 
observed: 
baseline: 
detail: 
source_log_ref: 
evidence quote: 
confidence: 
