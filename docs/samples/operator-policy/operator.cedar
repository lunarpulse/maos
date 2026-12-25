// Sample operator policy for `maos policy approve --policy operator.cedar` (Story 43.13).
//
// Set MAOS_OPERATOR_POLICY_FILE to this file for the Host to read it as a candidate; the Host
// serves only what `maos policy approve` approved. Keep the file owner-only (mode 0600).
//
// Allows exactly what the sample matrix approves: the shared door bearer may pause a Spirit.
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
