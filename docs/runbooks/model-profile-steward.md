# Model-profile steward procedure

## Purpose and limits

Use this procedure to review changes to model defaults, facts, currency policy,
and prices. The steward compares local before and after files with a dated
evidence note. It produces a review report, not an approval.

On 2026-12-16 the operator decided that collection is manual and on demand.
A person or agent may collect evidence by hand. Do not schedule collection or
collect from the network in CI. No spend is authorized. Do not use runtime
discovery. Revisit these limits only with an explicit operator ruling. The
steward and the checks below use local files and run offline.

## Collect evidence

Use vendor documentation and vendor model-list endpoints as sources. For each
claim, record the HTTPS source URL, access date, and a verbatim quote. Include a
relevant endpoint excerpt when available. Record the collection date and the
provider and model IDs the evidence supports. Use
[`model-profile-evidence.template.toml`](model-profile-evidence.template.toml)
as a starting point; keep its schema unchanged and replace the example evidence
values. The example is not evidence of a vendor claim.

URLs must use HTTPS and have a host, with an optional port. Do not include
userinfo, a query string, or a fragment. Put query-dependent facts in
`endpoint_excerpt` instead.

Never put credentials in the note, excerpts, report, or repository. Remove
credentials before recording source material. Credential-looking text anywhere
in the note, including comments, is refused; the whole diagnostic is withheld.
The tool also rejects invalid dates, invalid URLs, blank or overlong quotes,
unknown fields, and family evidence with fewer than two distinct IDs. Use
`boundary = "exact"` when only one snapshot is evidenced. Use `family` only
when the source supports the named family IDs. Do not infer a family-wide claim
from a single snapshot.

## Prepare and check a change

1. Save before copies of `xtask/model-profiles.toml`,
   `xtask/model-currency.toml`, and `xtask/provider-pricing.toml`. Keep them
   unchanged. Edit the reviewed files as the after state. Use an exact overlay
   when evidence covers only one snapshot; do not widen the change to a family.
   Record evidence for every affected provider and ID, including price-only
   changes and explicit retirement-policy list changes. Remove evidence IDs
   that do not correspond to a change.
2. Run the steward with the evidence note and both sets of files. The names
   below are examples of local working copies. Choose a report path that does
   not already exist; the tool refuses to overwrite it.

   ```sh
   cargo run --locked --offline -p xtask -- model-profile-steward \
     --evidence evidence.toml \
     --before before-profiles.toml --after xtask/model-profiles.toml \
     --before-policy before-currency.toml --after-policy xtask/model-currency.toml \
     --before-pricing before-pricing.toml --after-pricing xtask/provider-pricing.toml \
     --report steward-report.json
   ```

3. Declare the expected resolved-row changes in a local TOML file. Each row
   names a `provider` and `id`, for example:

   ```toml
   expected_changes = [{ provider = "anthropic", id = "example-model" }]
   ```

   Replace the example with the actual expected rows. Run the independent diff
   and the currency check against the edited checkout:

   ```sh
   cargo run --locked --offline -p xtask -- model-profile-diff \
     --before before-profiles.toml --after xtask/model-profiles.toml \
     --before-policy before-currency.toml --after-policy xtask/model-currency.toml \
     --expected-changes expected-changes.toml
   cargo run --locked --offline -p xtask -- check-model-currency
   ```

4. Review the diff, evidence, and report together. Check each source and each
   affected ID. Resolve any unexpected or stale change and rerun the checks.
   Escalate every `default`, `price`, `retirement`, and `behavior` change to
   the operator, including explicit retirement-policy list changes. Only the
   operator approves the change. A successful check is not approval. Record
   the operator's decision with the change.

The reproducible diff report is the regenerated golden for this procedure.
Never rewrite historical goldens matching
`crates/maos-providers/tests/fixtures/anthropic_s3b_pre_cutover*.tsv`.

## Report and failures

The steward writes JSON to stdout and, if requested, to the new report file.
`schema` is `maos.model-profile-steward/v1`; `collected` is the note's date.
Each `changed` entry has `provider`, `id`, sorted `kinds`, evidence `boundary`,
and evidence URL list `evidence`. Kinds are `default`, `price`, `retirement`,
`behavior`, `provenance`, and `new`. Each `escalations` entry names a
`provider`, `id`, and escalation `kind`. `approval` is always `required`.
Keys are sorted and JSON is ASCII-escaped for reproducible review.

Exit 0 means the evidence and local changes are coherent, not that they are
correct or approved. Validation failures exit 1. They include uncovered changes,
stale evidence, invalid evidence, and an existing report path. Command-line
argument errors may exit 2. Correct the inputs and rerun; do not replace an
existing report via the tool.

The tool cannot prove that a source is genuine, current, complete, correctly
quoted, or applicable to a claim. It does not contact vendors, discover runtime
behavior, authorize spend, make policy decisions, or approve changes. The
reviewer and operator remain responsible for those judgments.
