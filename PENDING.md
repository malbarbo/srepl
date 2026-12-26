# Pending

What is open, one line each, with where its detail lives.

- runtime: on wasmtime, the input that makes the 10,001st instance of a session, and each one after it, ends with `Why::Broken`, as if the cell were wrong. Choose a higher limit, or a `Why` of its own.
- runtime: `copying` frees the cycles that `drc` keeps, but spython found a program that it runs wrong, and that program was not kept. Find it, starting at commit `b438d93d` of spython, before `copying` becomes the default. The numbers are in `plans/done/001-first-version.md`.
- runtime: without `parallel_compilation`, the best time of a small cell went from 1.55 to 0.83 ms, and that of an input of 1,000 functions from 40 to 104 ms, on a loaded machine. Measure on an idle one and choose.
- runtime: `Wasmtime::new` takes a type of `wasmtime-wasi`, so each language depends on the same version of it. Choose whether srepl exports the crate.
- runtime: the Ctrl-C of Windows compiles for `x86_64-pc-windows-gnu`, and was never run.
- runtime: `Host` ran in Deno and Chromium only. Run it in Firefox and Safari, where the words of a trap are others.
