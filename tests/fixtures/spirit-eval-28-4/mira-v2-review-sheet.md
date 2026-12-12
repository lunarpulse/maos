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
Entry pmp-0912 covers Pump.4. Commissioning set the flowRate reference at 31.5 L/min; the bench run on 2026-03-04 reads 38 L/min, up from last week's 33 L/min trial. The suction line was bled.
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
Spool_3 is under review in ledger TN/2209-b. The crew calls the quantity tensionRead; it stands at 14.25 N now, against a baseline of 9.75 N. The reel tag is #77. The wire was freshly annealed.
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
Record frz.0071: Freezer_r (coreTemp) now shows -11 C. The door seal was replaced. The setpoint reference is -18 C; the alarm line at -15 C is not the reference.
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
Lathe_2 runout should be 0.04 mm by the spec sheet; the dial indicator now gives 0.125 mm. Ten minutes of warm-up preceded the check. Filed as dial/3318-r.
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
Vat_B holds the brine. Sample bottle 12 was used. Its acidity, logged as phLevel, was 7.2 at the last audit, which is the baseline, and reads 6.4 this morning. Log brine::0415.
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
Today Well_9 stands at -6.75 m for headLevel. The tape was weighted. The agreed baseline for headLevel is -3.5 m. Casing plate 440. Source: gw.log/2/118.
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
Crock.m was fed at 6 a.m. In ferment-note f/0033, riseHeight after 4 hours came to 31 mm, which is under the 48 mm benchmark; an earlier feeding gave 52 mm.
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
Tonight's emptying of Trap_6 (inventory no. 4471) shows 14 moths; the sheet calls this measure catchCount. The baseline for this trap is 40 moths per night. Run tag mt/0610-c. The lid was left unlatched.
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
Tank_7 levelPct reads 62.5 percent now; the signed reference is 62.5 percent. An older survey put it at 58. The hatch was shut. Run slip tk-318/B.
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
At the 14:00 check, airTemp on Cellar_k was -4 C. Rack 6 was restocked. The reference setpoint is -4 C. See cellar-log/0087.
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
The bilge was pumped twice. insp:HL/12 lists Hull_3 with leakCount 0 at closing inspection; the reference is 0.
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
The wort was chilled. The pre-boil figure was 1.038 SG. For Mash_c, specificGravity at end of boil is 1.045 SG; the reference is 1.045 SG. Entry brew.77#c.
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
Valve.n linePsi was 62 psi at the morning shift (log pr-3340). The foreman called this well below the usual level but gave no figure. Valve.p, a different valve, is designed for 75 psi.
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
Log ds-14 recorded Mast_8 sagDepth at 34 mm for the 08:00 reading. A later entry in the same log records 41 mm for that same reading; the supervisor noted that this later entry is disputed, with no ruling on which stands. The baseline is 30 mm.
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
