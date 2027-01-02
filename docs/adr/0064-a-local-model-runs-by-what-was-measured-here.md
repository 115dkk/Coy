---
status: accepted (2027-01-01)
---

# A local model runs by what was measured on this computer

The owner asked for [Strata](https://github.com/niko1221/strata) in Coy, so that people can run local models more sensibly. Strata is an inference engine of its own (MIT) for mixture-of-experts models that no card of a person holds: the busiest experts in the graphics memory, the others in the computer's, computed there by the processor. Its project has measured three to four and a half times the writing speed of llama.cpp on three computers with cards of 12 and 16 GB. That was against the build b11429. The one that Coy runs, b12977, has since been given a cache for experts, draft layers and other batch sizes, and nobody has compared it.

Looking into it showed a fault of Coy's own. Decision 3 of [ADR 0062](0062-local-models-run-on-every-computer-that-coy-runs-on.md) says that a model may be larger than the card. On Windows with NVIDIA's driver it may not: the older rules were left standing there, and refuse every model that the card does not hold.

## Decisions

1. **The rules of ADR 0062 hold for the build with CUDA too.** What a computer with an NVIDIA card can hold is the card and its own memory together, since such a card has memory of its own.
2. **The estimate goes by the context that the person has chosen,** not by the one that the model came with.
3. **Coy does not guess which settings are the fastest. It measures, when the person asks for it.** What helps depends on the card, its bus, the memory and the model, and a container without a card cannot say. The measurement runs the same text through the server with each setting that fits the model, and keeps the fastest. Where one has won, the usual settings run once more at the end, and it has to beat the better of their two runs: other work on the computer slows one run and not the next. On a busy processor the same settings wrote 0.7 tokens per second in one run and 22 in another. The result counts for this model, this context, this card and this version of the runtime, and no longer once one of them changes.
4. **The measured speeds are shown,** for reading and for writing. They are what tells a person whether a model is of use here.
5. **Strata is not taken in yet.** It would be a second runtime beside the first: a server in Python with its interpreter (65 to 98 MB), an engine for each family of models (up to 1.2 GB with CUDA), files in formats and with parts of its own, and a list of releases that changed ten times in the last nine days of 2026. None of it works without a card. Whoever wants it can use it today: it speaks the protocol of Coy's custom providers. It is judged again when the speeds of decision 4 can be set beside its own on the same computer.

## What it costs

A measurement keeps the local models busy for some minutes on a card, and for up to half an hour on a processor alone: the first run goes on for as long as the server reads and writes, and is given up after ten minutes without a word from it. A later one that falls far behind the fastest is cut short. It can be stopped, and messages wait for it. A conversation says so while it waits, and also when it waits for another answer of the local model or for the model to be loaded.
