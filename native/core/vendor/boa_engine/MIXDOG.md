# boa_engine 0.22.0, as modified for Mixdog

boa_engine 0.22.0 as published on crates.io (Unlicense OR MIT; the crate ships no licence file, `LICENSE-MIT` and
`LICENSE-UNLICENSE` here are those of its repository at tag `v0.22`), with one requirement of the manifest relaxed and two source
files changed, both marked `mixdog`. The manifest also drops the tests, the benchmark and the dev-dependencies, whose files are not
copied.

## `icu_normalizer` 2.4 is accepted

The release asks for `icu_normalizer = "~2.3.0"`. The workspace's `icu_collator` (`native/core/vendor/icu_collator`, 2.4.0) asks
for `~2.4.0`, and its collation data must stay at that release. Cargo keeps one version of a crate for every 2.x, so the two
cannot be resolved together, and a `[patch]` that puts a small `icu_normalizer` 2.3 in front of 2.4 is refused for the same
reason. What the engine uses of the crate (`ComposingNormalizer`, `DecomposingNormalizer`) is the same in 2.4. Boa's main branch
had the same requirement on 2026-12-22. `crates/mixdog-ultracode/tests/it/language.rs` runs what the relaxed requirements touch
(`text_beyond_ascii_is_normalized_and_named_as_unicode_says`).

## A limit that is reached in an async function comes out

Errors no script can catch (a loop or recursion limit, the instruction budget) end a function without rejecting its promise. Two
places did not expect one:

- `src/vm/opcode/await/mod.rs`: the two closures that resume a function after an `await` dropped what it ended with, so a limit
  reached after the first `await` vanished and the function's promise stayed pending for ever.
- `src/builtins/async_generator/mod.rs`: `AsyncGenerator::resume` asserted that the generator did not end so, and panicked, which
  ends the process in a release build.

Both now return such an error, and it comes out of `Job::call`. Only such an error: the reaction job of an `await` has no promise to
reject, and the engine asserts that its handler did not fail with one a script could catch. Covered by
`a_script_that_never_ends_is_ended` in `crates/mixdog-ultracode/tests/it/bounds.rs`.

This copy goes away, with its lines in `native/core/Cargo.toml`, once a release of Boa accepts the workspace's ICU4X and lets
these errors out.
