# srepl

A library for REPLs that compile each input to WebAssembly. A compiler turns
an input into a small WasmGC module, and srepl links it to the modules of the
inputs before it, runs it, and answers the `:` commands of the prompt. It
knows nothing of the language, so that
[sgleam](https://github.com/malbarbo/sgleam),
[spython](https://github.com/malbarbo/spython) and others can share it.

The first version is being written, by `plans/001-first-version.md`.

## License

MIT, in `LICENSE`.
