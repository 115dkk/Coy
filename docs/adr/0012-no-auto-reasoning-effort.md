---
status: accepted (2026-12-20)
---

# Auto reasoning effort is removed, so the lead thinks at the effort the user chose

The owner asked (2026-12-20) to delete the part of the harness that suppresses the lead's thinking. The rule files hold no such instruction: `LEAD.md` only says that the user never sees the thinking. What lowers the lead's thinking is Auto reasoning effort, which is on by default. A local ONNX judge restarts every turn at `medium`, judges again after every tool batch, never picks `max` or `ultra`, and replaces any effort the user set except `max` and `ultra` (upstream's `docs/auto-reasoning-effort.md`, removed with this decision). In the Terminal-Bench 2.1 run it chose `medium` or `low` for 696 of 825 decisions. Coy removes the judge, so every turn runs at the effort set for the route.

## Consequences

- **Deleted:** the effort judge (`mixdog-services/src/effort_judge`, the about 150 MB model download), the step judgments (`mixdog-agent/src/step_effort.rs`), the `autoEffort` module switch with the route fields that carry it, and `docs/auto-reasoning-effort.md`. Mid-conversation effort changes that the user makes keep using `EffortProjection`.
- ONNX Runtime stays, because memory embeddings use it.
- Cost goes up where Auto saved it (35% on the 2026-10-15 run, at a one-task score difference). That is the owner's trade.
