# S2 AC2 — Gemini billed output includes thoughts

Observed 2026-11-21 UTC. Developer plant count: **1**. No provider call or secret. The parent was `008a385683459d7e149bbc00c4e1e2a9cf26edec`. The full standalone exit ran in the root checkout, then the plant and restore ran in the existing course28 checkout at the same parent. The plant changed only the arithmetic branch in the provider implementation, not the test or canned response.

| Phase | Command (with `CI` and `GITHUB_ACTIONS` unset) | Observed result |
|---|---|---|
| Full standalone exit | `cargo test -p maos-providers --test usage_s2` | Exit 0, 16/16, 9.60 s tool wall |
| Plant | `cargo test --locked -p maos-providers --test usage_s2 gemini_counts_thoughts_as_billed_output -- --exact --nocapture` | Exit 101, 1 failing test, 1.18 s tool wall |
| Restore | `cargo test --locked -p maos-providers --test usage_s2 gemini_counts_thoughts_as_billed_output -- --exact` | Exit 0, 1/1, 1 s measured elapsed |

Plant at `crates/maos-providers/src/gemini.rs:178–180` and inverse anchored edit used for restore:

```diff
-    candidates.checked_add(thoughts).ok_or_else(|| {
-        ProviderError::Serde("usageMetadata candidates + thoughts tokens exceed u32".into())
-    })
+    let _ = thoughts;
+    Ok(candidates)
```

Named red at `crates/maos-providers/tests/usage_s2.rs:242`:

```text
test gemini_counts_thoughts_as_billed_output ... FAILED
assertion `left == right` failed
  left: (5, 8)
 right: (5, 29)
```

This is developer/orchestrator evidence for AC2 and the literal standalone command, not independent reviewer execution, a live billing measurement, or the final GA matrix. The earlier hosted workspace-target evidence remains separate.
