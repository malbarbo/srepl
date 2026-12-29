# Pending

What is open, one line each, with where its detail lives.

- runtime: `copying` frees the cycles that `drc` keeps, but spython found a program that it runs wrong, and that program was not kept. Find it, starting at commit `b438d93d` of spython, before `copying` becomes the default. The numbers are in `plans/done/001-first-version.md`.
- runtime: the Ctrl-C of Windows compiles for `x86_64-pc-windows-gnu`, and was never run.
- toy: the evaluator of the tests leaks what is in a cycle of closures, 416 KB in the unit tests of the toy by AddressSanitizer. Nothing of srepl leaks.
- runtime: `Host` never ran in Safari, where the words of a trap are others and the guard of `cell_functions!` was not measured. The tests of the page also pass in Firefox 153, run by hand on 2026-12-28.
- runtime: on swasm a tail call from a cell to another takes native stack, so two cells that tail call each other end in a stack overflow. It is in the `PENDING.md` of swasm.
- runtime: on swasm a function that a cell imports under a supertype of its type loses its own, and a cast to it in a third cell fails. It is in the `PENDING.md` of swasm.
- runtime: swasm, the default, does not build for Windows and macOS, which sgleam and spython also release, so they need the feature `wasmtime`. To port it is the next work. What an experiment with WAMR, where swasm comes from, found about them is in `plans/done/003-wamr-on-the-released-targets.md`.
- web: `make test-web-release` failed once, on 2026-12-28, with `error: Test failed`, while `make test-web` ran beside it on a loaded machine. The name of the test was not kept. It did not fail again in 250 runs, also in the same conditions. Keep the whole output if it does.
- session: the test `the_time_is_that_of_the_calls` fails if two calls of 5 ms take more than 200 ms, which a loaded machine may do. It was never seen failing.
- page: the page of simplecode has to be published with srepl at 0bfe7aa or later before any engine imports `wasm_trace`, or the engine does not start there.
- toy: `cargo clippy --workspace --no-default-features --all-targets -- -D warnings` fails on Linux, since nothing calls `repl` of `toy/src/main.rs` in a build with no runtime. `make check` does not build it.
- runtime: `cargo doc` warns of a redundant link target in the first line of `src/runtime/swasm.rs`. `make check` does not run `cargo doc`.
- runtime: find which of the limits of swasm in the items below are real, and which can be fixed, in swasm or here. What was measured is in "What a program loses with the default" of `plans/done/005-swasm-by-default.md`.
- runtime: swasm refuses a cell with SIMD, with two memories or with a 64-bit memory, as `Why::Broken`.
- runtime: the heap of swasm has at most 1 GiB, against 4 GiB on wasmtime. An array of 900 MiB is a `FullHeap`.
- runtime: on swasm the calls between cells take the stack of the thread, and not that of `Options`. A recursion between two cells fails before 16,000 calls on the main thread, and before 4,000 on a thread of 2 MiB.
- runtime: `Swasm` is not `Send`, and `Wasmtime` is.
- runtime: on swasm a Ctrl-C ends only code that calls `env.check_interrupt`. Only `Swasm::stopper` ends a loop that does not ask.
- runtime: on swasm a frame has no offset, a trap has at most 1,024 frames, and an exception that nothing caught or a stop of `Swasm::stopper` has none.
- runtime: the stdin, stdout and stderr of the WASI of swasm are a `File` each, so a program can not give a buffer in memory, and the path of a directory has to be UTF-8 with no `::`.
- runtime: code that computes for long is slower on swasm. The only number is from WAMR, 187 ms against 126 ms for `fib(32)`, so measure it on swasm.
- all: the workflow has not run since swasm became the default. The first push is the first run of swasm on a real aarch64 and with the `musl-gcc` of Ubuntu, and of the flags of Windows and macOS. See `plans/done/005-swasm-by-default.md`.
