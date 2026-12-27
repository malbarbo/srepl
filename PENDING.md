# Pending

What is open, one line each, with where its detail lives.

- runtime: `copying` frees the cycles that `drc` keeps, but spython found a program that it runs wrong, and that program was not kept. Find it, starting at commit `b438d93d` of spython, before `copying` becomes the default. The numbers are in `plans/done/001-first-version.md`.
- runtime: the Ctrl-C of Windows compiles for `x86_64-pc-windows-gnu`, and was never run.
- toy: the evaluator of the tests leaks what is in a cycle of closures, 416 KB in the unit tests of the toy by AddressSanitizer. Nothing of srepl leaks.
- runtime: `Host` ran in Deno and Chromium only. Run it in Firefox and Safari, where the words of a trap are others.
