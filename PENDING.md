# Pending

What is open, one line each, with where its detail lives.

- runtime: `copying` frees the cycles that `drc` keeps, but spython found a program that it runs wrong, and that program was not kept. Find it, starting at commit `b438d93d` of spython, before `copying` becomes the default. The numbers are in `plans/done/001-first-version.md`.
- runtime: the Ctrl-C of Windows compiles for `x86_64-pc-windows-gnu`, and was never run.
- toy: the evaluator of the tests leaks what is in a cycle of closures, 416 KB in the unit tests of the toy by AddressSanitizer. Nothing of srepl leaks.
- runtime: `Host` never ran in Safari, where the words of a trap are others and the guard of `cell_functions!` was not measured. The tests of the page also pass in Firefox 153, run by hand on 2026-12-28.
- runtime: on WAMR a tail call from a cell to another takes native stack, so two cells that tail call each other end in a stack overflow. See `plans/done/002-wamr-runtime.md`.
- runtime: on WAMR a function that a cell imports under a supertype of its type loses its own, and a cast to it in a third cell fails. See `plans/done/002-wamr-runtime.md`.
- runtime: on WAMR the time to instantiate a cell grows with the cells before it, from 12 us at 1,000 to 350 us at 16,000. The fix is in the fork, whose `PENDING.md` has it.
- runtime: `Wamr::export` looks at each export for each name, so a cell that publishes 2,000 names takes 5 ms to publish them.
- runtime: each `Wamr::call` maps a stack of 64 MiB and frees it, about 3 us. One stack for the session would do, if its limits of the auxiliary stack follow the module.
- runtime: on WAMR with musl, calls between cells on the main thread overflow between 70 and 80 deep, so a release for musl can not use it yet. The fix is in the fork, which has to read the limit of the stack. `cells_call_each_other_400_deep_on_wamr` is the known failure. See `plans/003-wamr-on-the-released-targets.md`.
- runtime: WAMR does not build for Windows and macOS, which sgleam and spython also release. What it takes, and what the fork has to give, is in `plans/003-wamr-on-the-released-targets.md`. It needs a machine or a workflow with the source of the fork to test it.
- web: `make test-web-release` failed once, on 2026-12-28, with `error: Test failed`, while `make test-web` ran beside it on a loaded machine. The name of the test was not kept. It did not fail again in 250 runs, also in the same conditions. Keep the whole output if it does.
- session: the test `the_time_is_that_of_the_calls` fails if two calls of 5 ms take more than 200 ms, which a loaded machine may do. It was never seen failing.
- page: the page of simplecode has to be published with srepl at 0bfe7aa or later before any engine imports `wasm_trace`, or the engine does not start there.
