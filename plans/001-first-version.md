# The first version of srepl

Status: draft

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

1. Each input becomes WasmGC modules, each with a linear memory of its own.
   Only GC references and functions pass from one to another, as imports and
   exports. Nothing is serialized and no earlier module runs again.
2. The last export of a name wins. srepl has no notion of redefinition: what
   it means is in the code that each compiler generates.
3. The execution layer is copied from sc, which moves to srepl later. The
   loader of `.so` files and the session of clang stay in sc.
4. The shell of the commands is part of this version. The line editor is a
   second stage, after a decision about the fork of rustyline that sgleam
   uses.
5. The project is a repository of its own, called srepl.

## What was checked

On 2026-12-26, with small modules written by hand, on wasmtime and on Node:

- A module reads a struct through a mutable global that another module
  exports, and calls a function of the other module through its table.
- The two modules must declare the type in equal recursive groups. With the
  two types of a group in the other order, both engines refuse to link.
- A module can declare a subtype of a type of an earlier module, and
  `ref.test` in the earlier module accepts its objects.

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
the host's, such as WASI. A name that the session does not have, or whose
type does not match, is a bug of the compiler, and the error says the name.

The contract of a cell:

- The code of the user runs in `run`, never in the start function. A host in
  the browser can not give WASI to a start function on the memory that the
  module exports (`ENGINE.md` of simplecode).
- A value that `run` computes goes into a mutable global that starts null.
- A cell that uses WASI exports its memory as `memory`, and writes out what
  it keeps in a buffer of its own before `run` returns.
- The recursive group of a type is the same, member by member and in the
  same order, in every cell that names the type.
- Two types with the same structure are one type for wasm. A language where
  they differ at run time puts an identity in the object.

### Redefinition

A name of the session is any text the compiler chooses, and need not be the
name the user wrote.

- In a language where old code keeps the old definition, such as Gleam, a
  redefinition publishes a new export. Code already linked holds the old one.
  A compiler that has to import the old one later publishes it under a
  name that is never used again, such as `repl1.x`.
- In a language where old code sees the new definition, such as Python, the
  first definition publishes a mutable global, and the calls read the
  function from it. A redefinition imports the global and writes to it. It
  publishes nothing.

### A cell that fails

The cells of an input run in order. The names of a cell are published once
its `run` returns. When a cell traps, throws, exits or is stopped, its names
are not published, the cells after it do not run, and the session goes on
with what was published before.

A language where the effects before a failure stay, such as Python with
`x = 1` and then `1 / 0` in one input, compiles the input to two cells. The
first declares the global of `x` and can not fail, and the second writes to
it. What the global means while it is null is up to the language.

What a cell wrote to the globals and the objects of earlier cells stays
written after a failure. So does what it printed.

## The interfaces

```rust
/// What a language gives to a session.
pub trait Compiler {
    /// The cells of `input`, or the reason it does not compile, which the
    /// compiler has already shown.
    fn compile(&mut self, input: &str) -> Result<Vec<Cell>, Refused>;
    /// The first `ran` cells of the last `compile` ended well, so their
    /// definitions are in scope from now on, and the others are not.
    fn ran(&mut self, ran: usize);
}
```

`Session<C: Compiler, R: Runtime>` has the table of names and one method that
runs an input. It gives back how the input ended and the time spent in `run`,
without the compilation. The language shows a value itself, inside its cell.

`Runtime` is the trait of `src/loader/runtime.rs` of sc: instantiate a module
with its imports, find an export, call a function. An implementation runs on
wasmtime, and the other on the `env.wasm_*` primitives of `ENGINE.md`, for an
engine that is itself a wasm module.

The shell asks four things of a REPL:

```rust
pub trait Repl {
    fn run(&mut self, input: &str) -> Outcome;
    fn type_of(&mut self, expression: &str) -> Result<String, Refused>;
    /// What Enter does with the input and the cursor: run it, or open a line
    /// with an indentation.
    fn enter(&mut self, input: &str, cursor: usize) -> Enter;
    fn complete(&mut self, input: &str, cursor: usize) -> Completion;
}
```

`Outcome` tells an input that ran, with its time, from one that failed and
from one that ended the session with an exit code. The shell does not depend
on `Session` or on wasm, so a REPL that is not on wasm can use it.

## The execution layer

These parts come from sc: `src/loader/runtime.rs`, `native.rs`, `host.rs`,
`config.rs`, and from `native/ctrl_c.rs` what stops the code that runs. The
changes:

- The configuration of wasmtime turns on GC, function references, tail calls
  and exceptions.
- WASI also works on the memory that a module exports. The functions of
  wasmtime-wasi already read the memory that their caller exports, so this
  case needs no shim.
- `env.wasm_try`, from `engine/src/webassembly/wasmtime.rs` of sgleam: it
  calls a function and says whether a stack overflow ended the call.

What only the loader of C uses stays out until sc moves: a module compiled
ahead, reads and writes of a memory, the globals that the runtime makes,
`env.wasm_stack`, and `InRawMode`, which belongs to the line editor.

## The shell

It has `:help`, `:quit` and `:type`. `:time` is ready for a language to
register, since sc does not have it. A language registers the rest, such as
`:debug`, `:undo` or `:theme`. The action of a command gets the REPL, as in
spython. The three shells differ in small things, and this one:

- writes `<expr>` in the help;
- writes the errors of a command to stderr, as `ENGINE.md` says of an input
  that fails. sgleam and sc write them to stdout today;
- takes the two streams as arguments, so that a test reads them.

## The toy language

It lives in `tests/` and in an example that opens a prompt, and is not part of
the library. It has what a cell can pass to another and the two kinds of
redefinition, and nothing else:

- `Int` and functions as values, with closures;
- records, with a subtype;
- `let x = e` and `fn f(a: T) -> U = e`, which old code keeps;
- `var x = e`, `x = e` and `def f(a: T) -> U = e`, which old code sees change;
- `e`, which shows its value, and `fail`, which traps;
- `p; q`.

It has a type checker, since a WasmGC module needs the types, and writes the
modules with `wasm-encoder`.

The main test is the definition of a sequential language. For a list of
phrases, `p; q` in one input, compiled to as few cells as the toy can, prints
the same and leaves the same state as `p` and `q` in two inputs. The phrases
come from a generator with a fixed seed. An input that fails is outside the
property, and has tests of its own.

## Dependencies

- `wasmtime` 48 and `wasmtime-wasi` 48, for the native runtime, with the
  features sc uses, plus `gc-copying`.
- `wasmparser`, to list the imports of a cell in their order, which the
  runtime of the browser needs.
- `libc`, and `windows-sys` on Windows, for Ctrl-C.
- `wasm-encoder` and `wat`, for the tests only.

The native runtime is behind a feature, `native`, on by default, so that the
browser does not build wasmtime.

`unsafe` is needed in two places, both copied from sc: the handler of Ctrl-C,
and the calls to `env.wasm_*`.

## Steps

1. The crate, `flake.nix`, the lints and a `Makefile` with `check`, `test` and
   `coverage`.
2. The shell, tested with a REPL that is not on wasm.
3. The runtime on wasmtime, tested with modules in WAT.
4. The session, tested with modules in WAT: the last export wins, a cell that
   fails publishes nothing, a type in another order is refused with the name.
5. The toy language, the test of `p; q`, and the example.
6. The runtime of the browser, tested under Deno with the toy compiled to
   `wasm32-wasip1` and the host of simplecode, `src/wasm_host.ts`. The test
   finds simplecode by the variable `SIMPLECODE_DIR`, and fails without it. It
   is not part of the default tests.
7. Measurements, native and in Deno: the time to instantiate and run a cell,
   and the memory of a session of 1,000 inputs. On wasmtime, with the
   collectors `drc` and `copying`, to choose one.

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
- **One memory for all the cells.** It saves about 1.1 MB per input in sgleam
  (`plans/009-wasm-browser-repl.md` there), but it needs a change in the
  linker of the fork of Gleam. It can come later without a change here, as an
  import of a name of the session.

## Out of this plan

- The line editor, the highlighting, the themes and the history.
- The adoption by sgleam, spython and sc. sgleam still needs its fork of the
  compiler to order the recursive groups and to import from an earlier input,
  and generic functions compiled again in each input.
- `:undo`.
- Freeing the instance of an earlier input. A `Store` of wasmtime keeps every
  instance until it goes.
