// Story 24.1 — the explicitly provisioned operator policy the pre-24.1 daemon fixtures run
// under (SSO explicitly off, shared bearer): every operator request is permitted. A test
// fixture, not a shipped default: an unprovisioned daemon refuses every command.
permit(principal, action, resource);
