// Sample approval matrix for `maos policy approve --matrix matrix.cedar` (Story 43.13).
//
// This file is policy about the policy: `maos policy approve` refuses an operator policy that
// breaks it. Review it like the policy itself. A policy that allows more than the `approved`
// section is refused until this file is edited first, and a changed matrix is only taken with
// `--accept-matrix-change <sha256 of this file>`. Keep the file owner-only (mode 0600).
//
// Written in the Cedar syntax of the operator namespace; every entry carries one @matrix label.
//
// `forbidden`: requests no operator policy may ever allow. Write each as a permit that describes
// the forbidden requests. Here: the shared door bearer must never approve an approval.
@matrix("forbidden")
permit(principal, action == Operator::Action::"approval.approve", resource)
  when { context.actor_kind == "single_bearer" };

// `approved`: the baseline. Every request the operator policy allows must be allowed here too.
// Here: the shared door bearer may pause a Spirit. Add one entry per verb you intend to allow.
@matrix("approved")
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
