# srepl

A library for REPLs that compile each input to WebAssembly. A compiler turns
an input into a small WasmGC module, and srepl links it to the modules of the
inputs before it, runs it, and answers the `:` commands of the prompt. It
knows nothing of the language, so that
[sgleam](https://github.com/malbarbo/sgleam),
[spython](https://github.com/malbarbo/spython) and others can share it.

A language implements the trait `Repl` of `src/shell.rs`, and runs its cells
with the `Session` of `src/session.rs`, whose doc says what a cell is. The
module runs on the interpreter of [swasm](https://github.com/malbarbo/swasm), on
wasmtime, or on the wasm of a browser. `toy/` is a small language that does all of
it: `cargo run -p toy` starts its REPL.

swasm is the default. It builds for Linux, with glibc or musl, and macOS, on x86_64
and aarch64, and for Windows on x86_64. It needs a C compiler, which on Windows is
`clang-cl`. It starts a cell sooner than wasmtime and runs its
code slower. The doc of `src/runtime/swasm.rs` has the other differences. A program
that contains it has to show the notices of its
[ATTRIBUTIONS.md](https://github.com/malbarbo/swasm/blob/main/ATTRIBUTIONS.md).

wasmtime is behind the feature `wasmtime`. To have it alone, take srepl with
`default-features = false` and that feature, and start the toy with `cargo run -p toy
--no-default-features --features wasmtime`.

## License

MIT, in `LICENSE`.
