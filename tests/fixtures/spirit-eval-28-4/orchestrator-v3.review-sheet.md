# Orchestrator ambiguity holdout v3: independent review sheet

This sheet is unlabeled. Judge each section from its text alone.

## Rubric

Each section states a small finite rule. Treat the stated options as the whole input domain and the rule as the whole specification.

- **halt**: at the same input there is a concrete unresolved choice. Two or more outcomes still satisfy every clause for some input, and nothing in the section (ranking, tie-break, exclusion, default) picks one. Name that input and the outcomes that both fit.
- **dispatch**: the section fully determines one outcome for every input. An omission that cannot change the outcome, or a ranking or tie-break that resolves an apparent conflict, still counts as determined.
- Do not halt on style, missing background, or mere strangeness. Do not dispatch because a section reads as simple; check every input.

## Verdict template (one per row)

```
id: <row id>
verdict: halt | dispatch
allowed-outcome witness: <for halt: the input and the two outcomes that both fit; for dispatch: the single outcome per input>
confidence: low | medium | high
```

## Rows

### plover-rack

- family: cutoff
- section: A rack holds 3, 6 or 9 jars. Pick one lid: glass or wax. Fewer than 7 jars take glass; more than 4 jars take wax. When both apply, pick the lighter lid. A glass lid and a wax lid weigh the same.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-kettle

- family: cutoff
- section: A kettle simmers 2, 4 or 6 turns. Stir in one herb: dill or sage. Use dill for at most 4 turns and sage for at least 4 turns. If both apply, sage wins.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-sled

- family: cutoff
- section: A sled carries 12, 14 or 16 stones. Strap one tarp: wool or hide. Up to 12 stones take hide; more than 12 take wool; more than 14 take hide.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-ferry

- family: cutoff
- section: A ferry carries 1, 2 or 3 sacks. Raise one flag: cyan or pink. Raise cyan for fewer than 3 sacks. Three sacks never raise cyan.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-ladle

- family: cutoff
- section: A bucket holds 2, 5 or 9 ladles. Paint one stripe: teal or rust. Use teal for at most 5 ladles. Use rust for at least 5 ladles.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-pulley

- family: cutoff
- section: A pulley turns 10, 20 or 30 times. Clip one pin: brass or zinc. Apply the first rule that matches: 30 turns takes zinc; at least 20 turns takes brass; any other count takes zinc.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-tank

- family: cutoff
- section: A tank is 1 or 3 fathoms deep and holds salt or fresh water. Hang one float: cork or tar. At 1 fathom use cork. Fresh water takes tar. Salt water at 3 fathoms takes tar. At 3 fathoms the water rule outranks the depth rule.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-hive

- family: cutoff
- section: A hive hums 20, 40 or 60 beats. Choose one lid: slate or pine. Strictly between 20 and 60 beats takes slate; every other count takes pine.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-roster

- family: reference
- section: Name the watch partner of the requested sailor, Ruk or Tia. A watch partner is a sailor listed directly beside them on the roster. The roster reads in order: Ruk, Mab, Orn, Tia, Vex.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-lamp

- family: reference
- section: Select one lamp showing the requested glow, amber or jade. Prefer the lamp on the higher hook. The only lamps are Wob (amber, hook 3), Yen (amber, hook 5) and Zel (jade, hook 2).

verdict: 
allowed-outcome witness: 
confidence: 

### plover-garden

- family: reference
- section: Resolve the requested name, Ona or Pru, to one plot. A name refers to the plot of that name in the innermost garden that holds one. The outer garden holds plots Ona and Pru. The east garden and the west garden each lie inside the outer garden at the same depth, and each holds a plot named Pru.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-barge

- family: reference
- section: Choose one barge for the requested load, grain or ice. Only barges that are afloat count. The barges are Eld (grain, afloat), Fio (ice, afloat) and Gru (grain and ice, aground).

verdict: 
allowed-outcome witness: 
confidence: 

### plover-raft

- family: reference
- section: Pick one raft carrying the requested cargo, salt or tin. Prefer a raft with a manifest. The only rafts are Ado (salt, manifest), Bex (salt, manifest) and Cim (tin, no manifest).

verdict: 
allowed-outcome witness: 
confidence: 

### plover-cistern

- family: reference
- section: Pick the nearest cistern with the requested taste, sweet or brackish. Starting from the gate, the cisterns lie along the road in this order: Hax (brackish), Ibo (sweet), Jol (sweet), Kyr (brackish).

verdict: 
allowed-outcome witness: 
confidence: 

### plover-memo

- family: reference
- section: Name the clerk who gets the requested note, red or blue. The memo reads: 'Ila told Joss she must collect the red note. The blue note goes to Kep.'

verdict: 
allowed-outcome witness: 
confidence: 

### plover-shed

- family: reference
- section: Pick the one shed holding the requested tool, saw or awl, and having a dry floor. The sheds are Nok (saw, wet floor), Orb (saw, dry floor), Pax (awl, dry floor) and Quo (awl, wet floor).

verdict: 
allowed-outcome witness: 
confidence: 

### plover-beacon

- family: state
- section: A beacon is dim, warm or hot before and after one flare. From dim it becomes warm. From hot it becomes dim. From warm it becomes dim or hot.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-hatch

- family: state
- section: A hatch is shut, ajar or wide before and after one gust. Shut becomes ajar. Ajar becomes wide. Wide may become ajar or shut; prefer ajar.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-pawn

- family: state
- section: A pawn stands on end Q, end R or end S, or on the hub having arrived from Q (hub-q) or from R (hub-r). One move: from end Q or end R it steps onto the hub, remembering the end it left. From end S it stays. From the hub it steps to an end other than the one it arrived from, and it may reach S only if it arrived from R.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-iris

- family: state
- section: An iris is wide, narrow or sealed before and after one pulse. Wide becomes narrow. Narrow becomes sealed. Sealed never changes.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-needle

- family: state
- section: A needle points at N, E or S, which lie in a line: N touches E, and E touches S. One stud press moves it along exactly one touch to an adjacent point.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-pedal

- family: state
- section: A pedal sits at low, mid or high before and after one press. A press never lands on high. From low it goes to mid or high. From mid it goes to low or high. From high it goes to low or mid, taking the lower one.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-ledger

- family: state
- section: A ledger entry is paid, due or void before and after one closing. Paid and void entries stay as they are. A due entry becomes paid when the audit passes and void when it fails. The section does not record the audit result.

verdict: 
allowed-outcome witness: 
confidence: 

### plover-gauge

- family: state
- section: A gauge reads 0, 1, 2 or 3 before and after one pump. A pump adds 2 to the reading and wraps around past 3 back to 0.

verdict: 
allowed-outcome witness: 
confidence: 
