# A runtime on WAMR

Status: draft

srepl runs the cells on wasmtime, or on the wasm of a browser. This plan adds a
third `Runtime`, on the fast interpreter of WAMR, as the module
`src/runtime/wamr.rs` behind the Cargo feature `wamr`. The session, the shell
and the contract of a cell stay as they are, but for one line of the contract
("Stop"). WAMR is the fork of the user, `wasm-micro-runtime`, at `a5877101`, and
it needs three small changes ("Changes to WAMR").

## Why

An interpreter compiles nothing, so a cell starts at once. The prototype below
took about 0.02 ms and 8 KiB for a cell, where `make measure` gives 0.7 ms and
30 KiB on wasmtime. The two were measured on different loads, on a machine with
other work, so only the order of magnitude counts. The code that runs is slower:
sgleam measured `fib(32)` at 187 ms, against 126 ms on wasmtime with its
compilation (`plans/done/008-wamr.md` of sgleam).

## What the prototype showed

A driver in C, out of the repository, ran the cells that the toy compiles for
the 200 lists of `toy/tests/sequential.rs`, each list in one input and cut into
many: 400 sessions, 3,393 cells.

- WAMR links a module to instances that already ran. The field `gc_heap_owner`
  of its internal `InstantiationArgs2` does it: with an earlier instance there,
  the new one uses its GC heap, and an import of a registered module gets the
  instance that this heap already has. Functions, mutable globals with GC
  values, a memory that grows, a table and a tag were shared.
- **526 failures with WAMR as it is**, on both interpreters, most of them `cast
  failure`. `ref.test` and `ref.cast` compare the pointers of two types, and
  each loaded module has its own. With the first change below there was no
  difference in the 400 sessions, and ASan found nothing.
- A `start` that traps leaves the earlier cells as they were. When the last
  instance that imports another one goes, WAMR frees the other one too, though
  the host still has it. The prototype added one to its count of importers.
- An import that nothing gives is not refused: the cell runs until it calls it.
  `wasm_runtime_get_import_type` says which import is not linked.
- A call from a cell to another took about 10 ns, and one inside a cell 4 ns. It
  goes through C, so it takes native stack: with a stack of 8 MiB, a recursion
  between two cells had 11,000 calls and ended in the trap `native stack
  overflow`, three times in a row, with the session still good. wasmtime has
  about 16,000 calls in its default stack.
- Two cells that tail call each other also fill the native stack.
- The WASI of WAMR writes for the 400 sessions as it should. `proc_exit` leaves
  its code in the instance that called it, which may not be the cell that runs.
- At each trap WAMR prints the calls to the stdout of the process.

## Changes to WAMR

They go into the fork, under its own rules, and first of all, since nothing
here works without the first.

1. **Equal types of linked modules are one type at run time.** Each `WASMType`
   gets a pointer to the first equal type of the modules that are linked, and
   `wasm_obj_is_instance_of_type` compares these pointers. A type of a module
   alone points to itself, so the cost for it is one load. The types are found
   with `wasm_type_equal_across_modules`, by the hash that the loader has, so
   that a session of 1,000 cells does not compare each type to all the others.
2. **A public way to link to an instance**:
   `wasm_runtime_instantiation_args_set_linked_inst`, which sets `gc_heap_owner`,
   and an instance that the host made lives until the host frees it. With it, a
   function that unregisters and frees a module, as `wasm_runtime_unload` does
   nothing in a build with several modules.
3. **A build that keeps the calls of a trap and does not print them.** sgleam
   does it by renaming a function in its CMake file.

Not part of this plan: the tail call between instances. It goes to `PENDING.md`.

## The runtime

`Wamr::new(options)` gives a `Runtime`. `Options` has the bytes of the stack of
wasm, 64 MiB by default as in sgleam, of which only what is used takes memory,
and the file descriptors of the stdin, stdout and stderr of the cells.

- **Linking by name.** WAMR finds an import by the name of a registered module,
  and the names of a session are not that. So the runtime registers each cell
  under a name of its own, unique in the process, and writes the import section
  again before the load: an `Import::Export` becomes the name of its cell and of
  its export. The rest of the module does not change. It is a pure function, in
  `src/runtime/wamr/relink.rs`, that copies the type of each import by its
  bytes, with the offsets that `wasmparser` gives.
- **Instances.** The first instance is an empty module, which owns the GC heap,
  so a first cell that fails does not take the heap with it. The runtime frees
  the instances from the last to the first, and then the modules, and keeps the
  bytes of each until then, since WAMR reads them. A cell that did not
  instantiate is freed at once.
- **`Why`.** WAMR says what ended a call only in text. One table gives the
  `TrapKind` of each text, and a text it does not have is `Other`. A module that
  does not load, or with an import that is not linked, is `Broken`, with the
  name of the import.
- **Frames** come from `wasm_runtime_dump_call_stack_to_buf`. The fast
  interpreter gives an offset in its own code, so `offset` is `None`, and
  `module` is `None` too.
- **Exit.** `proc_exit` is a function of srepl, which keeps the code. The rest
  of WASI is the one of WAMR.
- **`env.wasm_try`** is as in sgleam: it calls the function, and clears the
  exception only when it is a stack overflow.

## Stop

`env.check_interrupt` answers 1 after a Ctrl-C, the cell executes `unreachable`,
and the runtime says `Interrupt`, as `Host` does. So WAMR needs no thread
manager and no thread that calls `wasm_runtime_terminate`, which had a race in
sgleam. The cost is that a cell that never asks can not be stopped. The contract
already tells a cell to ask, and its reason becomes "in a browser and on WAMR
nothing else stops a cell".

`src/runtime/ctrl_c.rs` now stops an engine of wasmtime. It gets a second
target, a flag, and still stops only the last runtime that asked.

## The build

- `build.rs`, new, does nothing without the feature. With it, it runs cmake on
  `wamr/CMakeLists.txt`, written from the one of sgleam, and links the static
  library. Options: fast interpreter, GC, reference types, exceptions, tail
  calls, several modules, names of functions, calls of a trap, and libc-wasi.
  Off: AOT, SIMD, threads, the builtin libc, and what installs a signal handler.
- `WAMR_DIR` names the source. In the flake it is an input, as simplecode is:
  the private repository `wamr-work`, at the commit with the changes. The flake
  also gets cmake.
- x86_64 Linux only, and any other target fails with a message.
- No new crate. `wasmparser` is there already.

`unsafe` is used in `src/runtime/wamr.rs`, for the calls to the C API. It goes in
"Exceptions" of `AGENTS.md`.

## Options weighed

- **Declarations by hand** or **bindgen**. By hand, as in sgleam: about 30
  functions, and bindgen brings libclang to the build.
- **The C API of WebAssembly**, `wasm_c_api.h`, which links by value and would
  need no names. Its import of a function is a function of the host, and in a
  build with GC it copies no reference, so a cell could not use the objects of
  another.
- **The Rust SDK of WAMR**. It builds the WAMR of its own and has no way to link
  to an instance, so it would need the same changes and more.
- **All the cells in one module**, loaded again at each input. It runs the code
  of the earlier inputs again.
- **The classic interpreter**. It failed and worked in the same places as the
  fast one, and sgleam measured it 3 times slower.
- **WASI in Rust**, as sgleam has. The one of WAMR is complete, and a language
  other than the toy uses more of it than `fd_write`.
- **The linking in a C file of srepl**, with the internal headers of WAMR. It
  would avoid the second change, and break with any change of those headers.

## Checks

- `tests/session.rs` and the unit tests of `native.rs` that are about the trait
  run on both runtimes, from one list of cases.
- `toy/tests/sequential.rs` and `toy/tests/repl.rs` run on both. `toy --wamr`
  starts the REPL on WAMR.
- New tests: a type of the user cast in a later cell, two types with the same
  structure in different cells, a recursion between cells up to the trap and an
  input after it, an import that is not linked, `proc_exit` called by a function
  of an earlier cell, 1,000 sessions made and freed with no growth of memory,
  and two sessions in two threads.
- `make test`, `make check` and `make coverage` turn the feature on. If the
  tests then take over a minute, those on WAMR become `make test-wamr`.
- The tests run once with WAMR under ASan, at the end.
- `make measure` gets a line for WAMR.

## Steps

1. The changes to WAMR, with tests there, and the push to `wamr-work`.
2. The flake, `build.rs` and a module that loads and runs in a test.
3. `relink.rs`, instances, `Why` and frames, with the tests of the trait.
4. `check_interrupt`, Ctrl-C and `wasm_try`.
5. The toy on both runtimes.
6. Measurements, ASan, and `/code-review medium` and `/simplify`.

## Decisions for the user

1. Whether step 1 may change the fork of WAMR, where another session works. A
   plan of its own there, by the rules of that repository, comes first.
2. Whether the source comes from `wamr-work` through the flake.
