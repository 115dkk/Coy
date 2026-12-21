---
status: accepted (2026-12-20)
---

# Auto reasoning effort is removed, so the lead thinks at the effort the user chose

The owner asked (2026-12-20) to delete the part of the harness that suppresses the lead's thinking. The rule files hold no such instruction: `LEAD.md` only says that the user never sees the thinking. What lowers the lead's thinking is Auto reasoning effort, which is on by default. A local ONNX judge restarts every turn at `medium`, judges again after every tool batch, never picks `max` or `ultra`, and replaces any effort the user set except `max` and `ultra` (upstream's `docs/auto-reasoning-effort.md`, removed with this decision). In the Terminal-Bench 2.1 run it chose `medium` or `low` for 696 of 825 decisions. Coy removes the judge, so every turn runs at the effort set for the route.

## Consequences

- **Deleted:** the effort judge (`mixdog-services/src/effort_judge`, the about 150 MB model download), the step judgments (`mixdog-agent/src/step_effort.rs`), the `autoEffort` module switch with the route fields that carry it, and `docs/auto-reasoning-effort.md`. Mid-conversation effort changes that the user makes keep using `EffortProjection`.
- ONNX Runtime stays, because memory embeddings use it.
- Cost goes up where Auto saved it (35% on the 2026-10-15 run, at a one-task score difference). That is the owner's trade.

## Amended: the deletion in two steps (2026-12-21)

The first change (`19430917`) made Auto reasoning effort inert. The second deletes the judge and its wiring: the `effort_judge` module and its process host, the step judge, the turn judge with `run_host/auto_effort.rs`, the judge's thread kind, and the judge's install and download. `OrtRuntime` moved to `mixdog-services/src/onnx.rs`, because memory embeddings use it.

What clients and the data folder see stays until the Brand step (ADR 0007):

- the `autoEffort` module in the tool-module settings, now a constant that reads unsupported and not installed, with `info: null` as before (an upstream mismatch with the typed `EffortJudgeInfo`);
- `autoEffortBase` and `config/setAutoEffortBase`;
- the `effortAuto` and `autoEffort` route keys, `autoEffortCapable`, and the `routeAutoEffort` and `routeEffortAuto` flags.

Coy still shares `~/.mixdog` with an installed Mixdog, so converting those keys belongs to the import that copies `~/.mixdog` into `~/.coy`. Until then, a config save in Coy rewrites any stored Auto flag to off (the compatibility from the first change), which also turns Auto off for the installed Mixdog.

## Amended: the rest is deleted (2026-12-21)

Coy has kept its own data folder since ADR 0007's second step, so nothing it writes reaches an installed Mixdog any more, and the surface the previous amendment kept for clients and the data folder is deleted too:

- the `autoEffort` module, `autoEffortBase` and `config/setAutoEffortBase`, with the setup tool's action;
- the `effortAuto` and `autoEffort` route keys, `autoEffortCapable`, `savedEffortAuto`, the `routeAutoEffort` and `routeEffortAuto` flags, and `EffortJudgeInfo`;
- the save-time rewrite of a stored Auto flag to off.

Old data is read, not converted. A config's retired keys are dropped when it is read and are gone from the file after its next save; provider parameters are left alone. Session logs are never rewritten, and a header's old flags are ignored when a route is restored. A client that still sends a flag has it ignored, and a call to the removed method fails as an unknown method. A config the Mixdog import (ADR 0016) copies loses them the same way.
