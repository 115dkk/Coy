# boa_parser 0.22.0, with one requirement relaxed

boa_parser 0.22.0 as published on crates.io (Unlicense OR MIT; the licence files are those of its repository at tag `v0.22`).
No source file differs. The manifest asks for `icu_properties = "2.3.0"` where the release asks for `"~2.3.0"`, and drops the
dev-dependencies. The reason is in `../boa_engine/MIXDOG.md`: the same conflict, here through `icu_properties`, of which the
parser uses the `ID_Start` and `ID_Continue` sets.
