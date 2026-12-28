# The page: the host, the functions of a language and the exports

Status: draft.

An engine that is a wasm module runs its cells with `src/runtime/host.rs`, on
functions that simplecode gives it. This plan is the second of the three waves of
plan 013 of sgleam (`plans/013-wasm-repl-in-the-browser.md` there), which brings
its REPL on WebAssembly to the page. The reasons and the measures behind the parts
below are in that plan, and the user accepted there, on 2026-12-28, the new places
of `unsafe` and the move of the host to this repository, which is public.

What srepl gets:

1. the host, in TypeScript, which is in simplecode today;
2. the module, the index and the offset of each frame of a trap in a browser;
3. functions that a language gives to its cells on the page;
4. a module `page`, which writes the exports that a page calls.

Nothing here changes a compiler, and nothing names a language.

## The host

`web/` gets `wasm_host.ts`, `wasi.ts` and `wasm_memory.ts` of simplecode, and
`web/tests/` their three tests. The three import nothing else. The author read the
six files whole on 2026-12-28 and found nothing private in them. Some comments
name simplecode and the languages that use it, and lose these names. One author
wrote all of it, so the license of srepl covers it. The history stays in
simplecode, and the commit says from which commit the files come.

The tests import `jsr:@std/assert`. `web/deno.json` names its version, and
`web/deno.lock` its hash. `toy/web/` moves to that configuration, so there is one.

`docs/host.md` gets the section "Modules" of `ENGINE.md` of simplecode, which is
the contract of `env.wasm_*`, and `ENGINE.md` points to it. The rest of `ENGINE.md`
stays, as it is the contract of simplecode with its engines.

The input `simplecode` leaves the flake, and `SIMPLECODE` and the import map leave
the Makefile. The workflow gets a job, on Linux, that runs `make test-web`, with
the version of Deno in the workflow, as the runner does not have it.

simplecode then imports `srepl/` in its `deno.json` from
`raw.githubusercontent.com` at a commit, as it does with sinteract, and deletes
the six files. `worker.ts` and the tests that stay import from there.
`tools/check_env_imports.py` gets the new function of the next section.

## The frames of a trap

`wasm_frames` writes the offset and the name of each frame, and engines read that
format, so it does not change. A new function has the rest:

`wasm_trace(buf, cap) -> len`: the frames of the last trap, a line each, innermost
first, with four fields between tabs: the index of the function, the offset in the
module in hex, the name of the module, and the name of the function. What the
browser does not say is empty. A tab or an end of line in a name is a space.

| | Module | Index | Offset |
|---|---|---|---|
| V8 | in the URL, before the hash | yes | yes |
| SpiderMonkey | at the start of the name, before a `.` | yes | yes |
| JavaScriptCore | no | yes | no |

- `Host` fills `Frame::module` and `Frame::index` from it.
- `wasm_call`, `wasm_instantiate` and `env.wasm_try` raise `Error.stackTraceLimit`
  to 1,000 while the code runs, and put it back, as Chromium keeps 10 frames. Other
  browsers ignore it.
- `env.wasm_try` keeps the frames of the overflow it caught, so a function that the
  cell calls after it reads them, with `srepl::runtime::host::frames()`.
- A cell of a name that the browser changes, such as one with a `-` or a space, has
  a test.

An engine that imports `wasm_trace` does not start on a host without it. So
simplecode gets the new commit of srepl, and is published, before any engine that
imports it.

## The functions of a language

On WAMR a language gives a `HostFunction`, a closure. On the page a cell can only
import an export of a module, and the engine is one, so the functions are exports of
the engine. `HostFunction` stays as it is.

```rust
srepl::cell_functions! {
    /// The table that `Host::new` takes.
    pub static FUNCTIONS;
    "lang" "measure" => fn lang_measure(text: i32, size: i32) -> i32 = measure;
}

fn measure(memory: &Memory, text: i32, size: i32) -> i32 { ... }

let host = Host::new(FUNCTIONS);
```

- The macro writes, for each line, `extern "C" fn lang_measure`, with
  `#[unsafe(no_mangle)]`, and an entry of the table with the module, the name and
  the name of the export. The parameters and the results are `i32`, `i64`, `f32`
  and `f64`.
- `Host::new(table)` asks `wasm_export(0, export)` for each one, once, and gives
  the handle to each import with that module and name. Any other import is of the
  host, as today. `Host` stops being `Copy`. An export that the engine does not have
  is a panic with its name, as it is a bug of the build.
- `Memory` has `read(address, len) -> Option<Vec<u8>>` and
  `write(address, &[u8]) -> Option<()>`, on `wasm_memory_read` and
  `wasm_memory_write`, and `None` is a range outside the memory. It is the memory
  that the cells share, the `memory` that the last cell with one exported. `Host`
  notes its handle after each instantiation. A static has the handle of the call
  that runs, since an export has no argument for it. A run inside a run puts back
  the one before.
- A function has no way to end the cell, but for the exit of WASI, which the host
  has. A language that has to stop returns a number, and its cell traps.

**The guard.** A stack overflow inside the engine leaves its state broken. So the
export first makes 1,200 nested calls that do nothing. If the stack ends there,
nothing of the engine has run. The export has no frame on the linear stack: it calls
the guard, and then a function that is never inlined. Each call of the guard ends
with a `write_volatile`, without which the compiler removes it.

**The mark.** After the guard, the export marks that a function runs, and at its
end that it ended. The guard comes before the mark, so an overflow there leaves no
mark. If `Host::call` gets a trap with the mark set, or a function starts with it
set, as after an `env.wasm_try` that caught an overflow, the engine traps out of
its own export. The page then replaces it, as after a panic.

## The exports of a page

`src/page.rs`, for wasm only, writes what `ENGINE.md` of simplecode asks of an
engine, which each language writes by hand today:

```rust
pub trait Page: Sized + 'static {
    /// The language, over the shell.
    type Repl: shell::Repl;
    /// Runs once, before anything else, such as the handler of a panic.
    fn init() {}
    /// A session with `code` loaded, or none, after it showed why.
    fn open(code: &str, config: Config<'_>) -> Option<Self>;
    fn shell(&mut self) -> &mut Shell<Self::Repl>;
    /// `code` formatted, or none, after it showed why.
    fn format(code: &str) -> Option<String>;
}

srepl::page!(Toy: version, repl_ready, repl_complete);
```

- `page!` writes `repl_new`, `repl_run`, `repl_destroy`, `format`,
  `string_allocate`, `string_deallocate` and `cstr_deallocate`, and the optional
  exports that it names: `version`, `repl_ready`, `repl_complete`,
  `repl_coverage`, `font_face`. The page looks at which of these exist. Each has a
  trait of its own (`Version`, `Coverage`, `Fonts`), so an export without its
  function does not compile. `repl_ready` and `repl_complete` come from the shell.
- `Config` gives the value of a key of `key=value`, and ignores the ones that
  nobody asks for.
- `repl_run` shows the text of the commands on stdout, and their errors on stderr,
  or on what `Page::errors` gives, as sgleam shows them on stdout. The answer is 0,
  1 or 2, by `shell::Status`.
- `repl_complete` answers `c <start>` with a candidate in each line, `i <spaces>`,
  or 0.
- The functions that pass strings are public, `page::text(ptr, len)` and
  `page::c_string(String)`, for the exports that a language has besides these. A
  text with a NUL byte is an error on stderr, and the answer is 0.

`shell::format_duration` becomes public, for a language with a `:time` of its own.

## The toy

The toy keeps its binary, which `toy/web/` runs. Two examples of it are of type
`cdylib`, since a library `toy.wasm` would have the name of the binary:

- `toy/examples/page.rs`: the exports of a page, over the toy. A test drives them
  as `worker.ts` of simplecode does.
- `toy/examples/functions.rs`: a session with cells written by hand, in the text
  format, whose functions read and write their memory, recurse, and panic. Its
  dependency `wat` is already one of the tests of srepl.

## Tests

Each runs in Deno, and in Chromium if `CHROMIUM` names it, or says that it
skipped. The workflow has Deno only. `make test-web` stays under a minute.

- Frames: a trap in a cell that another cell called gives the module, the index and
  the offset of both, also for names with a space and with a `-`. An overflow gives
  more than 10. An overflow that `wasm_try` caught gives its frames after it. The
  words of SpiderMonkey and JavaScriptCore are strings in a unit test, as today.
- Functions: one reads and writes the memory of the first cell when a later cell
  calls it; an address outside is `None`; a memory that grew; a name that the table
  does not have.
- The guard: 60 overflows in a recursion that calls a function, and 1,000 that
  `wasm_try` caught in one run, after which the engine answers the next input, with
  its linear stack where it was. The same in the release build, after `wasm-opt
  -Oz`, which shows that the guard is still there. `binaryen` enters the flake.
- The mark: a panic in a function ends the engine, also inside `wasm_try`.
- Page: `repl_new` with a code that is refused, `repl_run` with its three answers,
  a command and its error, a completion of each kind, a cursor inside a character,
  a `format` that refuses, and a text with a NUL.

## Options

- **`wasm_frames` with more fields.** Not chosen: engines read each line as an
  offset and a name.
- **The table of functions made by the host, from `ENGINE.md`.** Not chosen: the
  host would know a language.
- **The guard as a check of how much stack is left.** No browser says it.
- **The history of the host moved with it.** Not chosen: the commits of simplecode
  mix it with private code.

## Steps

Each is a commit, or a few, with its checks. The user approves each push.

1. The host, its tests and `docs/host.md` in srepl. The toy uses it, the flake and
   the Makefile lose simplecode, and the workflow gets the job. Push.
2. simplecode imports the host from srepl. Its tests, its page and `make
   check-imports` pass as before.
3. `wasm_trace` and the frames, in the host and in `Host`.
4. The functions of a language, with the guard and the mark.
5. `page`, `format_duration`, and the example of the toy. Push.
6. simplecode takes the new commit, for `wasm_trace`.

At the end, `/code-review medium` and `/simplify` over the commits, and the plan
is closed. The third wave, in sgleam, is the first use by a language.

`AGENTS.md` changes with each step: the layout, `make test-web`, and in
"Exceptions" the `unsafe` of `src/page.rs`, of the functions of a language and of
the examples of the toy.
