# A trial: does Gecko do as Coy's second engine?

Mozilla's own build of Gecko, unchanged, with a front end of a few scripts in the place of Firefox's (`app/`). It has no window of its own. The trial opens pages, takes frames from it, types a composed syllable, plays a clip, and does so without a fence and behind the one that Coy puts around its engines ([ADR 0002](../../../docs/adr/0002-browser-engine-in-a-daemon-owned-process.md), [ADR 0029](../../../docs/adr/0029-the-engine-can-do-no-more-than-show-pages.md)). Nothing of it is part of a release.

```sh
node run.mjs --gecko <unpacked Firefox ESR> --out <folder> --what measure
node run.mjs --gecko … --out … --what sites --urls "https://example.com/ https://www.naver.com/"
```

`--around <program>` puts what `cargo build -p coy-engine-fence --features around --example around` builds around it on Windows, and `--how` says how much of the fence that is (`How` in `windows/around.rs`). The workflow `servo-spike` runs all of them when `gecko` is switched on. `--log` is Gecko's own `MOZ_LOG`.

## What was found (2026-12-26, Firefox ESR 153.9.0)

Without a fence all of it works on both systems: Naver, GitHub's sign-in and DCinside look as they should, H.264 with AAC plays, a syllable is composed with its caret in the right place, a press counts as a person's, and a page at rest is not painted once in two seconds. A frame of 1280 by 800 pixels takes 6 ms from Gecko into memory on Windows, and 13 ms on a Linux that was busy with other things.

**On Linux the engine's fence as it is stops Gecko.** The rules of Landlock for `/proc/self/…` are for the first process, so one that it starts cannot read its own, and the C library needs that to find its stack. With a fence of a trial that was not kept, all of it worked with Gecko's own sandbox switched on. It let through, beyond what Servo has:

- starting programs, but only those in Gecko's folder;
- `/proc` to read: with it the command lines of the person's other programs, though not their memory, their variables or what they have open;
- the call `seccomp`, with which Gecko puts its page processes behind a filter of its own;
- the calls that change the rights and times of files. This was needed to take up an authority for certificates; whether a plain profile needs it was not tried.

**On Windows the engine's token stops Gecko before its window is there, because the person's own name counts for nothing in it.** With that name in both of its lists and all the rest of the fence as it is (`--how named`), everything works, as it does at the low level alone (`low`). Leaving out the mark of other browsers' fences (`unmarked`) changes nothing. It fits what was read in Gecko's source: its processes find each other over pipes that are made with the system's own rights, which let in whoever has made them, by name. A process with the person's name reads what the person may read, and at the low level it changes nothing.

Gecko's sandbox works in there. The process for pages is at the low level with a list of names that alone count, and those for media at the level below.
