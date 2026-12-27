# A runtime on WAMR

Status: done on 2026-12-27, from `fef1a52` to `f64307b`

Two subagents reviewed the draft on 2026-12-26. One checked the side of WAMR,
with experiments on the prototype and ASan. It found that a cell that fails to
instantiate can not be freed, that the hash of the loader does not serve across
modules, that the finding R006 of WAMR makes a cast between cells answer wrong,
that an old exception comes back in a later cell, that WASI has a state for each
instance, and that a large default stack takes the address space. The other
checked the side of srepl. It found that the frames have to say their cell, that
the runtime has to look at the Stop by itself, and that the features, the
coverage and the types of `Instance` and `Export` were left to guess. The text
below has the corrections.

srepl runs the cells on wasmtime, or on the wasm of a browser. This plan adds a
third `Runtime`, on the fast interpreter of WAMR, as the module
`src/runtime/wamr.rs` behind the Cargo feature `wamr`. The session, the shell
and the contract of a cell stay as they are, but for what they say of a Stop. WAMR
is the fork of the user, `wasm-micro-runtime`, at `a5877101`, and it needs
changes ("Changes to WAMR").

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
- When the last instance that imports another one goes, WAMR frees the other one too, though
  the host still has it. The prototype added one to its count of importers.
- An import that nothing gives is not refused: the cell runs until it calls it.
  `wasm_runtime_get_import_type` says which import is not linked.
- A call from a cell to another took about 10 ns, and one inside a cell 4 ns. It
  goes through C, so it takes native stack: with a stack of 8 MiB, a recursion
  between two cells had 11,000 calls and ended in the trap `native stack
  overflow`, three times in a row, with the session still good. wasmtime has
  about 16,000 calls in its default stack.
- Two cells that tail call each other also fill the native stack.
- The WASI of WAMR writes for the 400 sessions as it should, but each instance
  has a state of its own: a file that one opens does not exist in another.
  `proc_exit` leaves its code in the instance that called it, which may not be
  the cell that runs.
- A cell that traps while it is instantiated can leave a function in a table, or
  an object in a global, of an earlier cell. WAMR frees the instance, and the
  next use reads freed memory, by ASan.
- At each trap WAMR prints the calls to the stdout of the process.

## Changes to WAMR

They go into the fork, by its plan `plans/005-link-to-an-instance.md`, and first
of all, since nothing here works without them:

1. Equal types of all the modules have one number, which casts compare.
2. A public way to link a new instance to one that ran, and to unload a module.
   All the linked instances live until the first goes, also one that failed, and
   they share its WASI context ("Decisions of the user").

That plan waits for two groups of the plan 004 of the fork, which fix the
defects R006 and R051 and change the same lines.

Not part of either plan, and for `PENDING.md`: the tail call between instances,
and a function imported under a supertype, which loses its own type, so that a
cast to it in a third cell fails.

## The runtime

`Wamr::new(options)` gives a `Runtime`. `Options` has the bytes of the stack of
wasm, 64 MiB by default as in sgleam, of which only what is used takes memory;
the files of the stdin, stdout and stderr, which it owns; and the arguments, the
environment and the directories of WASI.

- **`Instance` and `Export` are plain data**, with no pointer and no `Drop`: the
  number of a cell, and the number, the name and the kind of an export. `Session`
  drops the runtime before its names, so one can outlive the runtime.
- **Linking by name.** WAMR finds an import by the name of a registered module,
  and the names of a session are not that. So the runtime registers each cell
  under a name of its own, unique in the process, whose text lives as long as
  the module, and writes the import section again before the load: an
  `Import::Export` becomes the name of its cell and of its export. The rest of
  the module does not change. It is a pure function, in
  `src/runtime/wamr/relink.rs`, that reads each import with the `BinaryReader`
  of `wasmparser` and copies the bytes of its type. A compact import becomes
  single ones, since WAMR does not read it.
- **Checks before the load**, since WAMR says little or nothing: the number of
  the imports, that the host has each one it is asked for, the type of
  `env.wasm_try`, and that a function is `[] -> []` when it is called. An import
  that WAMR did not link, by `wasm_runtime_get_import_type`, has another type.
  The messages have the names of the cell, not the new ones.
- **Instances.** The first is an empty module, which owns the GC heap and the
  WASI state. When the runtime goes, it frees the first, and with it all the
  others, and then the modules and their bytes. A module that was refused before
  the instantiation is freed at once, and one that failed in it is not.
- **Stacks.** An instance is made with a stack of 64 KiB, which a start function
  also gets, and the 64 MiB are only of the `exec_env` that calls `run`. With
  64 MiB for each, 300 cells that call one another took 20 GB of address space.
- **`Why`.** WAMR says what ended a call only in text. One table gives the
  `TrapKind` of each text, and a text it does not have is `Other`, as a full GC
  heap, which stops at 1 GiB. A trap or an exit in the instantiation is `Trap` or
  `Exit`. A module that does not load or link is `Broken`. No memory for an
  instance is `Full`.
- **After a failure** the runtime takes the text and the frames, and clears the
  exception. Without it, a later cell that calls a function of the one that
  trapped ends with the old trap.
- **Frames** are taken while the calls are there, by the function that sgleam
  puts in the place of `wasm_interp_create_call_stack`, which also keeps WAMR
  from printing. `wasm_copy_callstack` gives the instance and the function of
  each, and so the name of the cell and of the function. It keeps the innermost
  1,024, since a longer trace makes each overflow that `env.wasm_try` catches
  slow. The fast interpreter has an offset in its own code, so `offset` is
  `None`.
- **Exit.** `proc_exit` is a function of srepl, which keeps the code. The rest
  of WASI is the one of WAMR.
- **State.** The functions of the host find the runtime that called them in a
  thread local, set for the time of a call, since WAMR runs a start function in
  an `exec_env` of its own.
- **`env.wasm_try`** is as in sgleam: it calls the function, and clears the
  exception only when it is a stack overflow.

## Stop

`env.check_interrupt` answers 1 after a Ctrl-C, the cell executes `unreachable`,
and the runtime says `Interrupt`, as `Host` does. The runtime also looks at the
flag before each instantiation and each call, for cells that end before they
ask, and `start` clears it. So WAMR needs no thread manager and no thread that
calls `wasm_runtime_terminate`, which had a race in sgleam. The cost is that a
cell that never asks can not be stopped. The contract already tells a cell to
ask. Its reason, and the doc of `Runtime::start`, now say that in a browser and
on WAMR nothing else stops a cell.

`src/runtime/ctrl_c.rs` now stops an engine of wasmtime. What it stops becomes
an enum: that engine, or a flag. It still stops only the last runtime that asked.

## The build

- `build.rs`, new, only says when it runs again if the feature is off. With it,
  it runs cmake on `wamr/CMakeLists.txt`, written from the one of sgleam, always
  as a release build, and links the static library. On: fast interpreter, GC,
  reference types, exceptions, tail calls, several modules, names of functions,
  the copy of the calls, libc-wasi, and `WASM_STACK_GUARD_SIZE=65536`, without
  which nested `env.wasm_try` ended the process. Off: AOT, SIMD, threads, the
  builtin libc, and what installs a signal handler.
- `WAMR_DIR` names the source. In the flake it is an input, as simplecode is:
  the private repository `wamr-work`, at the commit with the changes. The flake
  also gets cmake.
- x86_64 Linux only, and any other target fails with a message.
- No new crate: `wasmparser` is there, and `libc` is optional already.
- Features of srepl: `wamr = ["dep:libc"]`, apart from `native`, and both can be
  on. `ctrl_c.rs` is there with either. The toy gets a feature `wamr` too, off by
  default. `toy --wamr` starts the REPL on it, and in a build with `wamr` and no
  `native` it is the only one. A build for wasm32 has neither.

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
  would avoid part of the second change, and break with any change of those headers.

## Checks

- The cases of `tests/session.rs`, and those of `native.rs` that are about the
  trait, run on both runtimes, from one list. What is of wasmtime stays in
  `native.rs`: the limits of the store, the epoch and the collectors. The loops
  of the tests of a Stop ask, in the versions for WAMR.
- `toy/tests/sequential.rs` and `toy/tests/repl.rs` run on both. On WAMR the
  output goes to a temporary file, since a pipe can fill.
- New tests of the linking: a type of the user cast in a later cell, two types
  with the same structure in different cells, the case of R006, compact imports,
  an import exported again, an import that is not linked, and an export used
  after its instance was dropped.
- New tests of a failure: a recursion between cells up to the trap, and an input
  after it; a trap in the start function and in a segment, after a function and
  an object went to an earlier cell; a function of a cell that trapped, called
  later; `proc_exit` in a function of an earlier cell; nested `env.wasm_try`.
- New tests of a Stop: between two cells, and with a runtime of each kind in the
  process. Two sessions run in two threads.
- A test with a process of its own makes and frees sessions, and fails if the
  resident memory of the last ones grows.
- `make test`, `make check` and `make coverage` turn the feature on, from one
  variable, which `scripts/coverage.sh` uses in both of its calls of cargo.
  `make check` also lints `wamr` alone. If the default tests then take over a
  minute, the lists on WAMR go to a target of their own, and the rest, which
  covers `wamr.rs`, stays.
- The tests run once with WAMR under ASan, at the end.
- `make measure` gets a line for WAMR.
- `AGENTS.md`, the README and the doc of `src/runtime.rs` change in the commits
  that make them untrue.

## Steps

1. The plan 005 of WAMR, and the push to `wamr-work`.
2. The flake, `build.rs` and a module that loads and runs in a test.
3. `relink.rs`, instances, `Why` and frames, with the tests of the trait.
4. `env.check_interrupt`, Ctrl-C and `env.wasm_try`.
5. The toy on both runtimes.
6. Measurements, ASan, and `/code-review medium` and `/simplify`.

## Decisions of the user

1. The fork of WAMR changes by its plan 005, which the user approved on
   2026-12-26. It starts after groups 5 and 7 of the plan 004 of the fork.
2. The cells share the WASI context of the first instance, approved with that
   plan. The others were WASI in Rust, with only the functions that a language
   asks for, or a state for each cell, as a limit in the contract.
3. The source of WAMR comes from `wamr-work` through the flake, and `WAMR_DIR`
   can name a local copy instead, for work on both.

The user approved the plan on 2026-12-26. The work starts when the plan 005 of
the fork is done.

## What landed

The runtime, its tests, `toy --wamr` and a line in `make measure`, as planned.
The cases of `tests/session.rs` and those of the trait are in `tests/runtimes/`.
In one run, with the machine loaded, a cell took 33 us on WAMR, against 408 us on
wasmtime with `copying` and 658 us with `drc`.

What differs from the text above, or was decided on the way:

- An `Export` has the number of its cell and its name, and no kind: the lookup of
  WAMR says if it is a function. `CellId` has the index of the module, and the
  runtime has one list of modules.
- `relink.rs` also writes the export section, with a dot before each name but
  `memory`, since WAMR gives a meaning to names such as `_start`. It leaves the
  name section out, and the runtime keeps it.
- `Wamr::new` fails with an error of its own, `StartError`.
- A trap has the innermost 1,024 frames, and an exception that nothing caught has
  none.
- An `unreachable` is an interrupt only if `env.check_interrupt` told a cell of
  the Stop.
- WAMR is built with the extended constant expressions, which wasmtime accepts.
- An import of a function with another type is found by the descriptor of the
  import, and of the other kinds by the text of the error of the instantiation,
  since the descriptors of WAMR do not have the tags.
- The fork changed twice more: `367dc0e2` says that an import of a registered
  module is linked, and `78674ac1` lets a read-only source be configured.

The tests of WAMR ran under ASan at the end. It found no error in WAMR, and no
leak but one in the evaluator of the toy. The test of the memory fails there,
since the memory of ASan itself grows in the first sessions: in a run of 6,400
sessions it was the same from the 800th on, with ASan and without it.

`/code-review medium` found six defects, all fixed. What was left out is in
`PENDING.md`.
