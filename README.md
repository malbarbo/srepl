# srepl

A library for REPLs that compile each input to WebAssembly. A compiler turns
an input into a small WasmGC module, and srepl links it to the modules of the
inputs before it, runs it, and answers the `:` commands of the prompt. It
knows nothing of the language, so that
[sgleam](https://github.com/malbarbo/sgleam),
[spython](https://github.com/malbarbo/spython) and others can share it.

A language implements the trait `Repl` of `src/shell.rs`, and runs its cells
with the `Session` of `src/session.rs`, whose doc says what a cell is. The
module runs on wasmtime, or on the wasm of a browser. `toy/` is a small language
that does all of it: `cargo run -p toy` starts its REPL.

## License

MIT, in `LICENSE`.
