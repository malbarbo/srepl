# Pending

What is open, one line each, with where its detail lives.

- runtime: `copying` frees the cycles that `drc` keeps, but spython found a program that it runs wrong, and that program was not kept. Find it, starting at commit `b438d93d` of spython, before `copying` becomes the default. The numbers are in `plans/done/001-first-version.md`.
- runtime: the Ctrl-C of Windows compiles for `x86_64-pc-windows-gnu`, and was never run.
- toy: the evaluator of the tests leaks what is in a cycle of closures, 416 KB in the unit tests of the toy by AddressSanitizer. Nothing of srepl leaks.
- runtime: `Host` never ran in Safari, where the words of a trap are others and the guard of `cell_functions!` was not measured. The tests of the page also pass in Firefox 153, run by hand on 2026-12-28.
- runtime: on swasm a tail call from a cell to another takes native stack, so two cells that tail call each other end in a stack overflow. It is in the `PENDING.md` of swasm.
- runtime: on swasm a function that a cell imports under a supertype of its type loses its own, and a cast to it in a third cell fails. It is in the `PENDING.md` of swasm.
- runtime: swasm does not build for Windows and macOS, which sgleam and spython also release. What an experiment with WAMR, where swasm comes from, found about them is in `plans/done/003-wamr-on-the-released-targets.md`.
- web: `make test-web-release` failed once, on 2026-12-28, with `error: Test failed`, while `make test-web` ran beside it on a loaded machine. The name of the test was not kept. It did not fail again in 250 runs, also in the same conditions. Keep the whole output if it does.
- session: the test `the_time_is_that_of_the_calls` fails if two calls of 5 ms take more than 200 ms, which a loaded machine may do. It was never seen failing.
- page: the page of simplecode has to be published with srepl at 0bfe7aa or later before any engine imports `wasm_trace`, or the engine does not start there.
- toy: `cargo clippy --workspace --no-default-features --all-targets -- -D warnings` fails on Linux, since nothing calls `repl` of `toy/src/main.rs` in a build with no runtime. `make check` does not build it.
- runtime: `cargo doc --features swasm` warns of a redundant link target in the first line of `src/runtime/swasm.rs`. `make check` does not run `cargo doc`.
