# A trial: does Gecko do as Coy's second engine?

Mozilla's own build of Gecko, unchanged, with a front end of a few scripts in the place of Firefox's (`app/`). It has no window of its own. The trial opens pages, takes frames from it, types a composed syllable, plays a clip, and does so without a fence and behind the one that Coy puts around its engines ([ADR 0002](../../../docs/adr/0002-browser-engine-in-a-daemon-owned-process.md), [ADR 0029](../../../docs/adr/0029-the-engine-can-do-no-more-than-show-pages.md)). Nothing of it is part of a release.

```sh
node run.mjs --gecko <unpacked Firefox ESR> --out <folder> --what measure
node run.mjs --gecko … --out … --what sites --urls "https://example.com/ https://www.naver.com/"
```

`--around <program>` puts what `cargo build -p coy-engine-fence --features around --example around` builds around it, and `--how` says how much of the fence that is on Windows: `fence`, or `low` for the low level alone. The workflow `servo-spike` runs it on Windows with `gecko` switched on.
