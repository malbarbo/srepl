# The first version of srepl

Status: done, 2026-12-26, from d389479 to 180ff35

Two subagents reviewed the draft on 2026-12-26. One ran the runtime of sc and
the host of simplecode with cells written by hand. It found that Chrome
allows about 125 memories, which the user answered with one memory for the
session; that a cell with a null GC global does not start on the runtime of
sc; that a Stop looks like a trap in the browser; and that a failure to link
does not name the import on wasmtime. The other compared the interfaces with
the shells and the REPLs of sgleam, spython and sc. It found that the draft
could not run code that is not an input, that the output rule lost text, that
the result of a failure was not defined, and that the test of `p; q` could
pass with the linking wrong. The trait that compiled the inputs is gone,
since a session that takes cells needs none.

A library that runs a REPL whose inputs are compiled to WasmGC, with the
shell of its `:` commands, and a toy language that tests it. No language
uses it at the end of this plan. sgleam, spython and sc adopt it later, each
with a plan of its own.

## Why

sgleam and spython each have a compiler to WasmGC and no REPL on top of it.
sc has a REPL that loads one wasm module per input, for C. The three have
almost the same shell. What the REPLs of sgleam and spython need below the
compiler is the same: keep the modules of the earlier inputs, link the next
one to them, run it, and stop it.

"A principled approach to REPL interpreters" (van Binsbergen et al., Onward!
2020) calls a language sequential when running `p; q` has the effect of
running `p` and then `q` on the state that `p` left. The language of a REPL
is most often an extension of the base language that is sequential, with a
phrase as its entry point: an expression, a definition, a statement. Here
each language defines its phrases and compiles them. The state has two
parts. The names and their types belong to the compiler, and the values and
the functions belong to srepl.

## Decided with the user

On 2026-12-26:

1. Each input becomes WasmGC modules. The values pass from one to another as
   GC references and functions, as imports and exports. Nothing is
   serialized and no earlier module runs again. The modules of a session
   share one linear memory. The draft gave each module its own, and the user
   changed it after the review.
2. The last export of a name wins. srepl has no notion of redefinition: what
   it means is in the code that each compiler generates.
3. The execution layer is copied from sc, which moves to srepl later. The
   loader of `.so` files and the session of clang stay in sc.
4. The shell of the commands is part of this version. The line editor is a
   second stage, after a decision about the fork of rustyline that sgleam
   uses.
5. The project is a repository of its own, called srepl.
6. An input is compiled whole before any of it runs. sgleam compiles each
   statement after the one before it ran, so `io.println("a")` followed by a
   type error in the same input prints `a` today. It will print only the
   error, as spython does.
7. simplecode is an input of the flake, for the tests of step 6, with its
   version in `flake.lock`.
8. The license is MIT.

## What was checked

On 2026-12-26, with small modules written by hand, on wasmtime and on Node:

- A module reads a struct through a mutable global that another module
  exports, and calls a function of the other module through its table.
- The two modules must declare the type in equal recursive groups. With the
  two types of a group in the other order, both engines refuse to link.
- A module can declare a subtype of a type of an earlier module, and
  `ref.test` in the earlier module accepts its objects.
- In Chromium 156, a page holds 124 instances that define a memory, of one
  page each, and fails at the next. It holds 2,000 instances that import one
  memory. Deno does not have the limit.

The reviewer ran these on wasmtime 48.0.3, with the runtime of sc, and in
Deno, with `src/wasm_host.ts` of simplecode:

- Old code sees a function written to a shared global.
- After a trap, an exception that nothing caught, an exit or a stack
  overflow, the session goes on, and what the cell wrote stays.
- The functions of wasmtime-wasi work on the memory that their caller
  exports.
- `drc` runs out of memory with garbage that has cycles, and `copying` does
  not. The documentation of wasmtime says that `copying` is not ready, and
  spython got a wrong result with it.

## Modules and names

The compiler gives srepl a list of cells for an input:

```rust
pub struct Cell {
    /// The module, which exports a function `run`, `[] -> []`.
    pub wasm: Vec<u8>,
    /// The exports that later cells can import, each under a name of the
    /// session.
    pub publishes: Vec<Published>,
}

pub struct Published {
    pub name: String,
    pub export: String,
}
```

An import of module `repl` is a name of the session. Every other import is
the host's: WASI, `env.check_interrupt` and `env.wasm_try`. A name that the
session does not have, an import whose type does not match, and an export
that is missing are bugs of the compiler. The error says the name, and comes
before `run` is called.

The contract of a cell:

- The code of the user runs in `run`, never in the start function. A host in
  the browser can not give WASI to a start function on the memory that the
  module exports (`ENGINE.md` of simplecode).
- A value that `run` computes goes into a mutable global that starts null, or
  zero for a number. A cell that imports a mutable global declares it with
  the exact type of the export.
- The recursive group of a type is the same, member by member and in the
  same order, in every cell that names the type.
- Two types with the same structure are one type for wasm. A language where
  they differ at run time puts an identity in the object.
- A cell imports each name once, since the browser refuses the second.
- A cell calls `env.check_interrupt` at the entry of a function and at the
  head of a loop, through a counter, and executes `unreachable` when it
  answers 1. Nothing else stops a cell in the browser. On wasmtime the epoch
  stops it, and the import answers 0.
- An exit code goes from 0 to 125, the range of wasmtime-wasi.

### The memory

The first cell of a session that needs a linear memory defines it and
publishes it, and the later ones import it. A cell that calls WASI also
exports it as `memory`, since WASI works on the memory that its caller
exports. A cell that needs no memory has none. srepl treats the memory as any
other name.

What the memory holds is up to the language. A cell must not overwrite what
an earlier one keeps there. The runtime of the language can live in the first
cell, with its data and its stack, and publish its functions. Or each cell
can carry a copy of the same runtime at the same addresses, if what lasts
between calls survives the data segments of the next cell.

Text that waits to be written stays in one buffer in the shared memory, or is
written at once. A language with a buffer writes it out at the end of `run`,
and after a failure with a cell that does only that.

### Redefinition

A name of the session is any text the compiler chooses, and need not be the
name the user wrote.

- In a language where old code keeps the old definition, such as Gleam, a
  redefinition publishes a new export. Code already linked holds the old one.
  A compiler that has to import the old one later publishes each definition
  under a second name from the start, one that is never used again, such as
  `repl1.x`.
- In a language where old code sees the new definition, such as Python, the
  first definition publishes a mutable global, and the calls read the
  function from it. A redefinition imports the global and writes to it. It
  publishes nothing.

### A cell that fails

The cells of an input run in order. The names of a cell are published once
its `run` returns. When a cell traps, throws, exits or is stopped, its names
are not published, the cells after it do not run, and the session can go on
with what was published before. Whether an exit ends the session is up to the
language: a `panic` of Gleam exits with 1 and the REPL goes on, and an
`exit()` of Python ends it.

A language where the effects before a failure stay, such as Python with
`x = 1` and then `1 / 0` in one input, compiles the input to two cells. The
first declares the global of `x` and can not fail, and the second writes to
it. What the global means while it is null is up to the language.

What a cell wrote to the globals and the objects of earlier cells stays
written after a failure.

## The interfaces

A session runs cells and knows nothing of inputs:

```rust
impl<R: Runtime> Session<R> {
    pub fn run(&mut self, cells: &[Cell]) -> Ended;
}

pub enum Ended {
    /// Every cell returned. The time is that of the calls of `run`, without
    /// the instantiation.
    Returned(Duration),
    /// The first `ran` cells returned and are published.
    Stopped { ran: usize, why: Why },
}

pub enum Why {
    /// `proc_exit`, with its code.
    Exit(i32),
    /// A trap, an exception that nothing caught, or a Stop, with its frames.
    Trap(Trap),
    /// A cell that does not compile or link, which is a bug of the compiler.
    Broken(String),
}
```

A language compiles an input, calls `Session::run`, and keeps in its scope the
definitions of the cells that ran. The same call runs what is not an input,
such as a runtime, a file loaded at the start, or its tests. The language
writes the message of a failure. A frame names its cell on wasmtime, and the
browser does not say it. A cell shows the value of an expression itself.

`Runtime` is the trait of `src/loader/runtime.rs` of sc: instantiate a module
with its imports, find an export, call a function. An implementation runs on
wasmtime, and the other on the `env.wasm_*` primitives of `ENGINE.md`, for an
engine that is itself a wasm module.

The shell asks four things of a REPL:

```rust
pub trait Repl {
    fn run(&mut self, input: &str) -> Outcome;
    fn type_of(&mut self, expression: &str) -> Result<String, Refused>;
    fn enter(&mut self, input: &str, cursor: usize) -> Enter;
    fn complete(&mut self, input: &str, cursor: usize) -> Completion;
}

/// The REPL has already shown why.
pub struct Refused;

pub enum Outcome {
    Ran(Duration),
    Failed,
    /// The session is over, with an exit code.
    Exit(i32),
}

pub enum Enter {
    Run,
    /// Opens a line indented by this many spaces.
    Open(usize),
}

pub enum Completion {
    Nothing,
    Candidates { start: usize, names: Vec<String> },
    Indent(usize),
}
```

The language implements it over its compiler and its session. The shell does
not depend on `Session` or on wasm, so a REPL that is not on wasm can use it.

## The execution layer

These parts come from sc: `src/loader/runtime.rs`, `native.rs`, `host.rs`,
`config.rs`, and from `native/ctrl_c.rs` what stops the code that runs. The
changes:

- The configuration of wasmtime turns on GC, function references, tail calls
  and exceptions, and names the collector.
- The epoch deadline is set before the first instantiation of a
  `Session::run`, and not again before each call. wasmtime runs the
  initializer of a null GC global as code, so a cell with one traps on the
  runtime of sc. And a Ctrl-C between two cells then stops the second one. A
  trap in an instantiation is reported as a trap.
- WASI works on the memory that the caller exports, straight from
  wasmtime-wasi. The shim of sc for an imported memory stays out.
- A failure to link keeps the whole chain of errors of wasmtime, which has
  the name of the import.
- The runtime takes the size of the wasm stack. 512 KiB, the default, holds
  about 16,000 calls of a small function. The program that wants more runs
  the session on a thread with a stack that holds it.
- `env.wasm_try`, `(funcref, anyref) -> i32`, from
  `engine/src/webassembly/wasmtime.rs` of sgleam. It calls the function,
  `[anyref] -> []`, with the value, and answers 1 when a stack overflow ended
  the call. The part that reads the lines of Gleam stays in sgleam.
- The runtime of the browser asks `env.check_interrupt` after an
  `unreachable`, to tell a Stop from a fault. It drops the handles of a cell
  after its `run`, but for those of the published exports.

A Ctrl-C does not stop a cell that waits in a call of WASI, such as a read of
stdin, as in sc.

What only the loader of C uses stays out until sc moves: a module compiled
ahead, reads and writes of a memory, the globals that the runtime makes,
`env.wasm_stack`, WASI on an imported memory, and `InRawMode`, which belongs
to the line editor.

## The shell

It has `:help`, `:quit` and `:type`. `:time` is ready for a language to
register, since sc does not have it. A language registers the rest, such as
`:debug`, `:undo` or `:theme`.

`Shell<R: Repl>` runs an input and answers `Ok`, `Error` or `Quit` with an exit
code, and gives the names of the commands to the line editor. A command takes
nothing, a word, or code. For one that takes code, `enter` and `complete` pass
to the REPL the code alone, with the cursor moved into it. An action gets the
REPL and returns `Result<Outcome, String>`, so that `:time exit()` ends the
session. An input that starts with `::` is code, as in C++, and a blank one
runs nothing. A cursor inside a character goes back to the boundary before
it.

The three shells differ in small things, and this one:

- writes `<expr>` in the help;
- writes the errors of a command to stderr, as `ENGINE.md` says of an input
  that fails. sgleam and sc write them to stdout today;
- takes the two streams as arguments, so that a test reads them. They carry
  only what the shell writes.

## The toy language

It is a crate of the workspace, `toy/`, that is not published. Its binary
reads inputs from stdin, on wasmtime and in Deno. It has what a cell can pass
to another and the two kinds of redefinition, and nothing else:

- `Int` and functions as values, with closures;
- records, `type A(..)`, with a subtype, `type B < A(..)`, and a type test;
- `let x = e` and `fn f(a: T) -> U = e`, which old code keeps;
- `var x = e`, `x = e` and `def f(a: T) -> U = e`, which old code sees change;
- `e`, which shows its value, and `fail`, which traps;
- `p; q`.

It has a type checker, since a WasmGC module needs the types, and writes the
modules with `wasm-encoder`.

The main test is the definition of a sequential language. A generator with a
fixed seed makes lists of phrases, and three runs of a list print the same:

- all in one input, with as few cells as the toy can;
- the list cut into inputs at random places;
- a small evaluator of the syntax tree, which uses no wasm.

Each list ends with phrases that show every name in scope and call every
function, which is how the states are compared. The generator takes most
operands from the names already defined, and redefines them often. The test
fails if too few lists use an old definition after its redefinition. It has
to be seen failing with each of these on purpose: the first export wins, old
code reads the new name of a `let`, a `def` publishes a new global, and a
recursive group in another order. An input that fails is outside the
property, and has tests of its own.

## Dependencies

- `wasmtime` 48 and `wasmtime-wasi` 48, for the native runtime, with the
  features sc uses, plus `gc-copying`.
- `wasmparser`, to list the imports of a cell in their order, which the
  runtime of the browser needs.
- `libc`, and `windows-sys` on Windows, for Ctrl-C.
- `wat`, for the tests, and `wasm-encoder`, for the toy.

The native runtime is behind a feature, `native`, on by default, so that the
browser does not build wasmtime.

`unsafe` is needed in two places, both copied from sc: the handler of Ctrl-C,
and the calls to `env.wasm_*`.

## Steps

1. The workspace, `flake.nix`, the lints and a `Makefile` with `check`, `test`
   and `coverage`. `check` also builds for `wasm32-wasip1` without `native`.
2. The shell, tested with a REPL that is not on wasm.
3. The runtime on wasmtime with the collector `drc`, tested with modules in
   WAT: a null GC global in the first cell and after a Ctrl-C, a stopped
   loop, `wasm_try`, and a refused import that is named.
4. The session, tested with modules in WAT: the last export wins, a cell that
   fails publishes nothing, a Ctrl-C between two cells stops the second, and
   two cells write through one memory.
5. The toy language and the test of `p; q`.
6. The runtime of the browser, tested in Deno with the toy compiled to
   `wasm32-wasip1` and the host of simplecode: `src/wasm_host.ts`,
   `src/wasm_memory.ts` and `src/wasi.ts`. It is not part of the default
   tests.
7. Measurements, on wasmtime, in Deno and in Chromium: the time to instantiate
   and run a cell, and the memory of a session of 1,000 inputs. On wasmtime,
   also with `copying` and with garbage that has cycles. `copying` is a
   candidate only if the program that spython found wrong gives the right
   result.

## Options

- **Serialize the values between modules.** It works for numbers, strings and
  records, but a closure needs a reference to its code, a mutable object
  needs its identity, and the cost grows with the data at each input.
- **Run every input again at each step (replay).** It needs nothing of the
  engine, but it repeats the effects, and the cost grows with the session.
- **Linear memory, with degc.** A copy of the memory would give an undo, which
  a host can not do with the GC heap. degc converts whole programs today: it
  refuses an imported global with a GC reference, and the ids of its types are
  ranges that a later subtype breaks. It stays as the way out if WasmGC does
  not work.
- **A flag on each name, to create or to replace.** The mutable global gives
  the same with no notion of it in srepl.
- **Publish the names of a cell that failed.** The value may be null, and a
  language that wants the effects can split the input.
- **A memory for each cell.** Chrome allows about 125 in a page, whatever
  their size, so a session would end after as many inputs. And the buffer of
  an old cell would keep the text that its functions print later.
- **A trait for the compiler, which the session calls.** The session would
  need a second way in for what is not an input, and a way out for `:type`
  and the completion.

## Out of this plan

- The line editor, the highlighting, the themes and the history.
- The adoption by sgleam, spython and sc. The compilers of sgleam and
  spython have to import the memory, to order the recursive groups and to
  import from an earlier input. sgleam also compiles its generic functions
  again in each input.
- `:undo`.
- Host functions of a language on wasmtime. sgleam needs
  `sgleam.stack_overflow`, and an image in the terminal needs `env.draw_svg`.
  The first adoption adds the way to give them.
- A `Runtime` on WAMR, whose start is much faster than that of wasmtime
  (`plans/done/008-wamr.md` of sgleam). The code of the fork, read on
  2026-12-26 and not run, shares the memory, the tables, the mutable globals
  and the GC heap between modules that are instantiated together. It lacks a
  way to link a new module to instances that already run, and its doc says
  that a cast fails on an object that another module made, when the type is
  equal but declared in each. The trait has no type of wasmtime, so that it
  can be added.
- `Send` on the actions of the commands, which the line editor of sc needs.
  It is for the stage of the line editor.
- Freeing the instance of an earlier input. A `Store` of wasmtime keeps every
  instance until it goes, and refuses the one after 10,000.

## What landed

The seven steps, on 2026-12-26. The default tests cover 98.8% of the lines.

The details that the implementation decided:

- An instance and an export are types of each `Runtime`, and not numbers. The
  one of the browser tells the host when it is dropped, so the session drops
  nothing by hand.
- `Runtime::start` sets the epoch, and `Session::run` calls it once.
- A frame has the name of the module, from the name section, so a compiler
  names the cell there.
- `Trap` has no address of a memory fault, which only the loader of C uses.
- The session refuses a cell that imports a name twice, on every runtime.
- The action of a command also gets the text that it shows, to which it adds,
  since `:time` and `:theme` write a line. The shell writes it.
- `Shell::run` returns an `io::Result`, for a stream that can not be written.
- `Options` chooses the size of the stack and the collector. The default is
  `drc`.
- The toy tells two record types with the same structure apart by a second type
  in the recursive group of each, and not by a value in the object. The first
  field of a record is the function that shows it.
- The toy compiles an input to one cell, so an input that fails defines nothing.
- The flake takes the Rust of `rust-overlay`, as that of spython, since the one
  of nixpkgs has no standard library for `wasm32-wasip1`.

The main test was seen failing with each of the four mistakes of "The toy
language". It ran also with `copying`, on 1,000 lists, and passed.

### The measurements

1,000 inputs of the toy, in a release build, by `make measure`, run four times.
The machine had a load of about 50 on 20 cores, and the time of a run changed up
to 2.6 times, so the time is the lowest of the four, and only its order of
magnitude counts. It does not tell the two collectors apart.

| | an input | the part of the instantiation | memory of an input |
|---|---:|---:|---:|
| wasmtime, `drc` | 0.70 ms | 0.68 ms | 30 to 32 KiB |
| wasmtime, `copying` | 0.73 ms | 0.71 ms | 29 to 31 KiB |
| Deno | 0.08 ms | 0.03 ms | 23 to 24 KiB |
| Chromium | 0.11 ms | 0.06 ms | 26 to 34 KiB |

The memory of the process after a cell that makes objects that point to
themselves, and keeps none:

| objects | `drc` | `copying` |
|---|---:|---:|
| 1 million | 77 MiB | 45 MiB |
| 10 million | 351 MiB | 45 MiB |
| 100 million | 3.0 GiB | 45 MiB |

`copying` is not a candidate yet: the program that spython found wrong was not
kept, so nobody ran it here.

### What was left out

Each has a line in `PENDING.md`: `copying`, the limit of instances of wasmtime,
the parallel compilation, the export of `wasmtime-wasi`, the Ctrl-C of Windows
and a browser other than Chromium. The review also found that a toy input with
very many nested parentheses ends the process. It stays so, since the toy is
only for tests.
