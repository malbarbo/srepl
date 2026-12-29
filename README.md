# srepl

A library for REPLs that compile each input to WebAssembly. A compiler turns
an input into a small WasmGC module, and srepl links it to the modules of the
inputs before it, runs it, and answers the `:` commands of the prompt. It
knows nothing of the language, so that
[sgleam](https://github.com/malbarbo/sgleam),
[spython](https://github.com/malbarbo/spython) and others can share it.

A language implements the trait `Repl` of `src/shell.rs`, and runs its cells
with the `Session` of `src/session.rs`, whose doc says what a cell is. The
module runs on wasmtime, on the interpreter of swasm, or on the wasm of a browser.
swasm starts a cell sooner and runs its code slower. It is behind the feature
`swasm`, for Linux on x86_64 and aarch64, with glibc or musl. It needs a C
compiler, and its source in a directory `swasm` beside this one. `toy/` is a small
language that does all of it: `cargo run -p toy` starts its REPL.

## License

MIT, in `LICENSE`.
