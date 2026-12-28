# The host of an engine that is a wasm module

An engine that is a wasm module, and that compiles the user's code to
WebAssembly, hands the bytes of each module to its host, which instantiates and
runs them with the browser's WebAssembly. This is the contract between the two:
the functions of the `env.wasm_*` imports, and what they take from the rest of
the host. Nothing in them knows a language, and the same set serves every
engine. `web/wasm_host.ts` implements them, and `src/runtime/host.rs` calls
them.

What a page asks of an engine besides these, such as the exports that it calls,
is the contract of the page, and is not here.

## The rest of the host

The modules use three things that the page gives the engine:

- its WASI, `wasi_snapshot_preview1`, which `web/wasi.ts` implements;
- `env.check_interrupt() -> i32`: 1 if the user asked for a Stop, and 0
  otherwise;
- `env.draw_svg(ptr: i32, len: i32)`: shows the image at `ptr`/`len`, an SVG in
  UTF-8. It has no errno, so an address outside the memory traps.

An address in the engine's memory is a `u32`, and the whole 4 GiB of a wasm32
memory is usable. The host is wasm32 only. `web/wasm_memory.ts` checks every
address. A WASI call given an address outside the memory answers `EFAULT` before
it does anything. The `env.wasm_*` imports have no errno, so one given such an
address traps. An address outside a module's memory is the `-1` of
`wasm_memory_read` and `wasm_memory_write`.

## Modules

The host must run WebAssembly with GC, tail calls and exception handling
(`exnref`): the current V8, SpiderMonkey and JavaScriptCore do, and so does
wasmtime.

A **handle** is a number from 1 that names something the host keeps for the
engine: an instance, or one of its exports (a function, a global, a memory, a
table, a tag). 0 is nothing. A number is never reused, and a handle lives until
`wasm_drop`. The handle 0 given as an instance is the engine itself. Every
answer that is a handle is a new one -- two `wasm_export` of the same name, or a
reference that `wasm_call` returns each time -- and the engine drops each.

The host compiles a module with the synchronous `new WebAssembly.Module`, which
a worker allows at any size; Chrome's main thread does not, past 8 MB, so the
engine runs in a worker.

A **status** says how a call or an instantiation ended, with a **detail**:

| Status | Name    | Detail                                                  |
| ------ | ------- | ------------------------------------------------------- |
| 0      | `OK`    | --                                                      |
| 1      | `TRAP`  | its kind, below                                         |
| 3      | `EXIT`  | the code the module gave `proc_exit`                    |
| 4      | `STOP`  | -- (a host that stops a call itself; this one does not) |
| 5      | `ERROR` | -- (the message is in `wasm_error`)                     |

The kind of a trap: 1 interrupt, 2 stack overflow, 3 memory out of bounds, 4
integer division by zero, 5 integer overflow, 6 invalid conversion to integer, 7
indirect call of the wrong signature, 8 indirect call to null, 9 table out of
bounds, 10 `unreachable`, 0 anything else (an uncaught exception among them). A
module's `proc_exit` stops it with a trap of the host's, which the module's code
cannot catch, and the call answers `EXIT`.

## `wasm_instantiate(bytes: i32, len: i32, slots: i32, n: i32, out: i32) -> i32`

Compiles the module at `bytes`/`len` and instantiates it. `slots` points to `n`
slots, one for each import of the module in its order, of two `u32` each: a kind
and a value.

| Kind | The import is                                          |
| ---- | ------------------------------------------------------ |
| 0    | the host's default for its name, below                 |
| 1    | the handle in the value: an export of another instance |
| 2    | a new constant `i32` global of the value               |
| 3    | a new mutable `i32` global of the value                |

For kinds 2 and 3, the host writes the handle of the global it made back into
the value. A handle of kind 1 may be a function or a global whose type has a GC
reference in it: the host passes it as it is, checking nothing beyond what the
instantiation checks. That is how an entry imports what the one before it
defined, across modules, since WebAssembly makes identical recursive type groups
of two modules the same type.

The defaults (kind 0):

- `wasi_snapshot_preview1.*`: the engine's own WASI -- the same stdin, stdout,
  stderr and session of a scene -- on the memory the module imports, or, if it
  imports none, on the `memory` it exports, from the end of the instantiation (a
  start function cannot use it). A function the engine's WASI does not have
  answers `ENOSYS`;
- `env.check_interrupt`: the engine's, above;
- `env.draw_svg`: the engine's, above, on the memory as for WASI: an entry draws
  an image itself;
- `env.wasm_stack() -> i32`: an id of the stack of wasm frames that called it,
  the same id for the same stack, for `wasm_frames`.
- `env.wasm_try(f: funcref, x: anyref) -> i32`: calls `f(x)`, where `f` has the
  type `[anyref] -> []`, and returns 0, or 1 when a stack overflow ended the
  call. No WebAssembly code can catch a trap, so a module that has to go on
  after a stack overflow, like a test that runs the next `assert`, asks the
  host. The overflow is then the last trap, whose frames a function of the
  engine that the module calls next can read. An exit, a Stop, another trap and
  an exception go on as they would without it.

Any other import as a default is an `ERROR`.

Returns a status. With `OK`, the handle of the instance is at `*out`; else the
detail.

## `wasm_export(inst: i32, ptr: i32, len: i32) -> i32`

The handle of the export `ptr`/`len` (UTF-8) of the instance `inst`, or 0 if it
has none. `inst` 0 is the engine, which then calls its own functions through
`wasm_call`, and learns from the status how they ended.

## `wasm_call(func: i32, sig: i32, sig_len: i32, vals: i32) -> i32`

Calls the function `func`. `sig`/`sig_len` is its signature, as the parameters,
a `:` and the results, one letter each: `i` i32, `j` i64, `f` f32, `d` f64, `r`
a reference, as a handle (a function's or an extern's; a GC value never crosses
as a number). `vals` points to one `u64` for each parameter, an f32 in its low 4
bytes, and gets the results over them. It has room for the results, and for one
at least. Returns a status; the detail is in `vals[0]`.

## `wasm_error(buf: i32, cap: i32) -> i32`

The message of the last `ERROR`, or of the last trap, written to `buf`, `cap`
bytes at most. Returns its whole length: a longer message is asked again.

## `wasm_frames(id: i32, buf: i32, cap: i32) -> i32`

The frames of the stack `env.wasm_stack` gave `id` to, or of the last trap with
0, written as `wasm_error` writes. A line each, innermost first: the offset of
the frame in its module's code in hex (or `-`), a space and the function's name
(or nothing). A browser that does not say them gives none. Firefox writes the
name of the module and a `.` before that of the function.

## `wasm_trace(buf: i32, cap: i32) -> i32`

The frames of the last trap, written as `wasm_error` writes. A line each,
innermost first, with four fields between tabs: the index of the function in its
module, the offset of the frame in the module in hex, the name of the module,
and the name of the function. What the browser does not say is empty, and so is
a name that the module does not give. A tab in a name is a space.

| Browser | Module | Index | Offset | Frames        |
| ------- | ------ | ----- | ------ | ------------- |
| V8      | yes    | yes   | yes    | 1,000 at most |
| Firefox | yes    | yes   | yes    | 128 at most   |
| Safari  | no     | yes   | no     | not measured  |

Firefox joins the two names with a `.`, so the name of a module can not have
one, nor an `@` or an end of line. The frames of the engine, below the call, are
there too.

## `wasm_memory_read(mem: i32, addr: i32, dst: i32, len: i32) -> i32`

Copies `len` bytes of the memory `mem` at `addr` to `dst` in the engine's. `0`,
or `-1` past the memory's end.

## `wasm_memory_write(mem: i32, addr: i32, src: i32, len: i32) -> i32`

The other way around.

## `wasm_drop(handle: i32)`

The host forgets the handle. An engine drops what a session made at its end, so
a page that runs a program again and again keeps one session's instances.

## Stop

A module checks its `env.check_interrupt` now and then, as an engine does: at a
function's entry and a loop's head, through a counter in a global so that most
checks cost no call. When it answers 1, the module traps (`unreachable`), and
the engine, seeing a trap, asks `check_interrupt` itself to tell a Stop from a
fault. A `STOP` status is the same as a trap of a Stop.

A module may also remember the answer itself: it asks `check_interrupt`, sets a
global of its own to 1 and traps, and the engine reads that global after the
trap. Then the engine itself imports no `check_interrupt`.

A module that never checks cannot be stopped from inside. The page then has to
end the worker of the engine, and the session with it.
