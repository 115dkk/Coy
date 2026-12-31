---
status: accepted (2026-12-31)
---

# Local models run on every computer that Coy runs on

Coy wants freedom from servers and freedom from hardware (docs/what-coy-is.md). A model that runs on the person's own computer is where the two meet, and there Coy had the least to offer. The core came with a runtime for NVIDIA cards on Windows and for Apple's chips. A computer with a card of AMD or Intel, one without a card, and every Linux were told that local models are not supported. And what there was had no page: an agent had to be asked for it.

llama.cpp, whose server Coy runs, is also released in a build that uses any card through Vulkan and the processor where there is no card. It is 37 MB for Linux and 39 MB for Windows, a twentieth of the one for NVIDIA. Tried on 2026-12-31 in a container with four cores and no card: Coy installed it with Qwen3.5 0.8B in 14 seconds, and asked it for a word in a file. The first step came after 50 seconds, in which it read the 12,100 tokens that a task of Coy begins with, and each later one after 2 to 6 seconds. It used eight tools, not all of them well, and had the word after 83 seconds.

## Decisions

1. **Windows without NVIDIA's driver and every Linux get the Vulkan build.** Windows with that driver keeps the one with CUDA that it has had so far. Which one it is follows from the computer, and nobody is asked. A runtime that is installed stays the one of that computer, so that a probe that fails once does not have it downloaded anew.
2. **The runtime itself says which cards it can use** (`llama-server --list-devices`), with their memory. No tool of a maker is asked, and Coy keeps no list of cards. Until the runtime is there, only the computer's memory is known. An answer that Coy cannot read means that the processor does the work, and never that local models are not supported.
3. **A model may be larger than the card.** The server then puts into the card what fits and works on the rest with the processor (`--fit`). Coy says beforehand which it will be: all in the graphics memory, shared, or on the processor alone.
4. **Only a model that the computer cannot hold is refused.** What it can hold is its memory without 2 GB for everything else, or the memory of the card if that is more. The two are not added, because a card without memory of its own works in the computer's.
5. **Coy proposes a few models of different sizes and marks one,** besides the search on Hugging Face. It is the largest that the card holds, and otherwise the largest file of at most 4 GB that the computer can hold, since a processor is too slow for more. They are files that llama.cpp's own project has published, with their hash. A person who has never done this needs a first one to press.
6. **There is a page, Local models, in Settings.** It shows what the computer has, what is installed and what is on its way, and finds and removes models. The agents' setup tool stays.

## What it costs

A processor reads slowly, and an agent begins with a long text. The base instructions can be switched off for one model (docs/prompt-layers.md), and the server keeps what it has read for the next turn. The core gave up a request whose first word took longer than a minute. A local model has an hour, and 15 minutes to load.

The server keeps its attention cache packed, which is right for a card with little memory. A processor reads the beginning more than twice as fast from one that is not packed (50 seconds instead of 118), so it gets that where the memory allows. The server also keeps the prompts of other conversations in memory, up to 8 GB on any computer. Coy gives it half of what the model leaves.

## Considered

- **A build for each maker** (ROCm, SYCL, OpenVINO). Each serves the cards of one maker and is tied to versions of its drivers. Vulkan comes with the drivers that people have.
- **Ollama or LM Studio in the background.** Both can be used today, as a custom provider. As a requirement they would be one more program to install, with accounts and an update of its own.
