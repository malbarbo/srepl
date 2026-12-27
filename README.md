# srepl

A library for REPLs that compile each input to WebAssembly. A compiler turns
an input into a small WasmGC module, and srepl links it to the modules of the
inputs before it, runs it, and answers the `:` commands of the prompt. It
knows nothing of the language, so that
[sgleam](https://github.com/malbarbo/sgleam),
[spython](https://github.com/malbarbo/spython) and others can share it.

A language implements the trait `Repl` of `src/shell.rs`, and runs its cells
with the `Session` of `src/session.rs`, whose doc says what a cell is. The
module runs on wasmtime, on the interpreter of
[WAMR](https://github.com/bytecodealliance/wasm-micro-runtime), or on the wasm of
a browser. WAMR starts a cell sooner and runs its code slower. It is behind the
feature `wamr`, for Linux on x86_64 and aarch64, with glibc or musl. It needs
cmake, a C compiler, and a fork that is not published: `WAMR_DIR` names a checkout
of it, at the commit in `flake.lock`. `toy/` is a small language that does all of
it: `cargo run -p toy` starts its REPL.

## License

MIT, in `LICENSE`.
