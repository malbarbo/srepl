# The page: the host, the functions of a language and the exports

Status: done, on 2026-12-28, from 188af2c to 0bfe7aa. Reviewed on the same day by
two subagents, and approved by the user:

- One checked the frames, the functions and the page with prototypes in Deno,
  Chromium 156 and Firefox 153, and with the exports of sgleam rewritten over
  `page`. Because of it the guard has 64 large calls, the mark is checked after
  every call, the host keeps the error and not its text, and a cell has a rule
  for its name.
- One checked the text against the code, and the move of the host in copies of
  srepl and simplecode, whose 835 tests became 742 there and 93 here. Because of
  it there is one configuration of Deno, the examples of the toy need a feature,
  and each step says what is published and when.

Nothing ran in Safari. The new guard did not run with the functions of images of
sgleam, which the third wave tests.

An engine that is a wasm module runs its cells with `src/runtime/host.rs`, on
functions that simplecode gives it. This plan is the second of the three waves
of plan 013 of sgleam (`plans/013-wasm-repl-in-the-browser.md` there), which
brings its REPL on WebAssembly to the page. The reasons and the measures behind
the parts below are in that plan, and the user accepted there, on 2026-12-28,
the new places of `unsafe` and the move of the host to this repository, which is
public.

What srepl gets:

1. the host, in TypeScript, which is in simplecode today;
2. the module, the index and the offset of each frame of a trap in a browser;
3. functions that a language gives to its cells on the page;
4. a module `page`, which writes the exports that a page calls.

Nothing here changes a compiler, and nothing names a language.

## The host

`web/` gets `wasm_host.ts`, `wasi.ts` and `wasm_memory.ts` of simplecode, and
`web/tests/` their three tests. The three import nothing else. The author read
the six files whole on 2026-12-28 and found nothing private in them. Some
comments name simplecode and the languages that use it, and lose these names.
One author wrote all of it, so the license of srepl covers it. The history stays
in simplecode, and the commit says from which commit the files come.

`web/deno.json` is the one configuration of Deno, also for `toy/web/`, which
imports the host by its path. The Makefile gives it with `--config` to each
command, as Deno does not find it from `toy/web/`, and so does `measure.ts` to
`deno bundle`. The tests import `@std/assert`, whose version is in
`web/deno.json`, as the lint refuses a `jsr:` in the code. `web/deno.lock` has
its hash, and the tests run with `--frozen`.

`docs/host.md` gets the section "Modules" of `ENGINE.md` of simplecode, which is
the contract of `env.wasm_*`, and `ENGINE.md` points to it. It loses the names
of languages, and says itself what it now takes from other sections:
`check_interrupt`, `draw_svg` and the addresses. That the page ends the worker
after a Stop stays in `ENGINE.md`, with the rest, as it is the contract of
simplecode with its engines.

The input `simplecode` leaves `flake.nix` and `flake.lock`, and `SIMPLECODE` and
the import map leave the Makefile. The workflow gets a job, on Linux, that runs
`make test-web`. It installs the target `wasm32-wasip1` and the version of Deno
that the flake gives, as the runner has neither.

simplecode then imports `srepl/` in its `deno.json` from
`raw.githubusercontent.com` at a commit, as it does with sinteract, and deletes
the six files. `worker.ts`, `env.ts`, `env_test.ts` and `engine_test.ts` import
from there, and `deno.lock` gets the hashes. `tools/check_env_imports.py` gets
the new function of the next section with the commit that has it.

## The frames of a trap

`wasm_frames` writes the offset and the name of each frame, and engines read
that format, so it does not change. A new function has the rest:

`wasm_trace(buf, cap) -> len`: the frames of the last trap, a line each,
innermost first, with four fields between tabs: the index of the function, the
offset in the module in hex, the name of the module, and the name of the
function. What the browser does not say is empty. A tab in a name is a space.

| | Module | Index | Offset |
|---|---|---|---|
| V8 | in the URL, before the hash | yes | yes |
| SpiderMonkey | at the start of the name, before the first `.` | yes | yes |
| JavaScriptCore | no | yes | no |

V8 gives a function without a name the name of its module, and the host makes it
empty. SpiderMonkey does not tell the module `a` with the function `b.c` from
the module `a.b` with the function `c`, and the host splits at the first `.`. So
the contract of a cell says that a cell has a name, without a `.`, an `@` or an
end of line. The name of the engine, such as `toy.wasm`, comes cut there.

Deno writes the index 0 in each frame of `stack`. So the host reads the stack
with an `Error.prepareStackTrace` of its own, which gets the right index, and
puts back the one before.

- `Host` fills `Frame::module` and `Frame::index` from it.
- `wasm_call` and `wasm_instantiate` raise `Error.stackTraceLimit` to 1,000
  while the code runs, and put it back, as Chromium keeps 10 frames. Firefox
  keeps 128 at most. `env.wasm_try` runs inside one of the two.
- `env.wasm_try` keeps the overflow it caught, so a function that the cell calls
  after it reads the frames, with `srepl::runtime::host::frames()`. The host
  keeps the error, and writes its frames only when an engine asks: for 1,000
  overflows in Deno, that is 0.3 s, and 3.4 s with the text of each.
- A cell of a name that the browser changes, such as one with a `-` or a space,
  has a test.

`docs/host.md` gets the function. An engine that imports `wasm_trace` does not
start on a host without it, and `Host` imports it. So simplecode gets the new
commit of srepl, and is published, before any engine on this `Host`. Its `make
check-imports` refuses an engine that imports what its host does not have.

## The functions of a language

On WAMR a language gives a `HostFunction`, a closure. On the page a cell can
only import an export of a module, and the engine is one, so the functions are
exports of the engine. `HostFunction` stays as it is.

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
  `#[unsafe(no_mangle)]`, and an entry of the table with the module, the name
  and the name of the export. The parameters and the results are `i32`, `i64`,
  `f32` and `f64`.
- `Host::new(table)` asks `wasm_export(0, export)` for each one, once, and gives
  the handle to each import with that module and name. Any other import is of
  the host, as today. `Host` stops being `Copy`. An export that the engine does
  not have is a panic with its name, as it is a bug of the build.
- `Memory` has `read(address, len) -> Option<Vec<u8>>` and `write(address,
  &[u8]) -> Option<()>`, on `wasm_memory_read` and `wasm_memory_write`, and
  `None` is a range outside the memory. It is the memory that the cells share,
  the `memory` that the last cell with one exported. `Host` notes its handle
  after each instantiation. A static has the handle of the call that runs, since
  an export has no argument for it. A function that runs a cell is a panic.
- A function has no way to end the cell, but for the exit of WASI, which the
  host has. A language that has to stop returns a number, and its cell traps.

**The guard.** A stack overflow inside the engine leaves its state broken. So
the export first makes 64 nested calls that do nothing and take 67 KB of the
stack. If the stack ends there, nothing of the engine has run.

- Each call reads 128 numbers of 64 bits from a static, each with a
  `read_volatile`, makes the next call, and writes them back with a
  `write_volatile`. So the browser has to keep 1 KB on the stack for each. With
  1,200 small calls, V8 and SpiderMonkey put some calls inside others once the
  code is hot, and what they took fell from 56 to 11 KB and from 75 to 8 KB.
- The calls of the guard are the innermost frames of such an overflow, so they
  are few: 1,200 would fill the 1,000 of V8 and the 128 of Firefox, and no frame
  of a cell would be left. With 64, Firefox gives 62 of the cell.
- An overflow does not give back the linear stack of the calls it ends, until
  the run ends. So the guard has no local in memory, and the export only calls
  the guard and then a function of its own, never inlined, with the same
  parameters. Without optimizations the guard has one, and 100 overflows caught
  in a run break the engine. So `Cargo.toml` has `opt-level = 1` for `srepl` in
  the dev profile, and the doc of the macro asks it of a language.
- The guard takes 2 us in each call of a function.

**The mark.** After the guard, the export marks that a function runs, and at its
end that it ended. The guard comes before the mark, so an overflow there leaves
no mark. If the mark is set when a function starts, or when `wasm_call` or
`wasm_instantiate` returns to `Host`, whatever the status, the engine traps out
of its own export. The status can be OK, as `env.wasm_try` can catch an overflow
inside a function and the cell return. The page then replaces the engine, as
after a panic.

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
    /// Where the errors of the commands go.
    fn errors() -> impl Write { io::stderr() }
}

srepl::page!(Toy: version, repl_ready, repl_complete);
```

- `page!` writes `repl_new`, `repl_run`, `repl_destroy`, `format`,
  `string_allocate`, `string_deallocate` and `cstr_deallocate`, and the optional
  exports that it names: `version`, `repl_ready`, `repl_complete`,
  `repl_coverage`, `font_face`. The page looks at which of these exist. Each has
  a trait of its own (`Version`, `Coverage`, `Fonts`), so an export without its
  function does not compile. `repl_ready` and `repl_complete` come from the
  shell.
- `Config` gives the value of a key of `key=value`, and ignores the ones that
  nobody asks for.
- `repl_run` shows the text of the commands on stdout, and their errors on
  stderr, or on what `Page::errors` gives, as sgleam shows them on stdout. The
  answer is 0, 1 or 2, by `shell::Status`.
- `repl_complete` answers `c <start>` with a candidate in each line, `i
  <spaces>`, or 0. `repl_ready` answers -1 to run the input, or the spaces of
  the new line.
- `repl_coverage` answers 0 when nothing was measured, which is not the empty
  text, when all of it ran. `repl_destroy` of 0 does nothing.
- `page::text(ptr, len)`, `page::c_string(Option<String>)`, `page::init::<P>()`
  and `Config::new(&str)` are public, for the exports that a language has
  besides these. A text with a NUL byte is an error on stderr, and the answer is
  0.

`shell::format_duration` becomes public, for a language with a `:time` of its
own.

## The toy

The toy keeps its binary, which `toy/web/` runs. Two examples of it are of type
`cdylib`, since a library `toy.wasm` would have the name of the binary. They
need a feature of the toy, `page`, which only the builds for wasm turn on:
`cargo test` builds every example, and refuses a `cdylib` for musl. `make check`
runs clippy on them, with that feature and `--examples`.

- `toy/examples/page.rs`: the exports of a page, over the toy. A test drives
  them as `worker.ts` of simplecode does.
- `toy/examples/functions.rs`: a session with cells written by hand, in the text
  format, whose functions read and write their memory, recurse, and panic. It is
  a `Page` whose inputs are the cells, so it has no `unsafe`. Its dependency
  `wat` is already one of the tests of srepl.

## Tests

Each runs in Deno, and in Chromium if `CHROMIUM` names it, or says that it
skipped. `make test-web` has the debug build and stays under a minute. `make
test-web-release` runs the tests of the guard on the release build, after
`wasm-opt -Oz`, at the end of a plan. `binaryen` enters the flake for it. The
workflow runs only the first, in Deno.

- Frames: a trap in a cell that another cell called gives the module, the index
  and the offset of both, also for names with a space and with a `-`. An
  overflow gives more than 10. An overflow that `wasm_try` caught gives its
  frames after it, those of the cell too. The words of SpiderMonkey and
  JavaScriptCore are strings in a unit test, as today.
- Functions: one reads and writes the memory of the first cell when a later cell
  calls it; an address outside is `None`; a memory that grew; a name that the
  table does not have.
- The guard: 60 overflows in a recursion that calls a function, and 1,000 that
  `wasm_try` caught in one run, after which the engine answers the next input,
  with its linear stack where it was. A function gives the address of a local
  before and after, in the same run, as the end of a run hides a loss. The
  release build loses nothing, and the debug build 16 bytes for each overflow.
  The recursion has many locals, so that it ends in few calls. The release build
  shows that the guard is still there.
- The mark: a panic in a function ends the engine, also inside `wasm_try`. So
  does an overflow past the guard that `wasm_try` caught, when the cell returns
  and when it calls another function. A trap of the cell after a function ended
  does not.
- Page: `repl_new` with a code that is refused, `repl_run` with its three
  answers, a command and its error, a completion of each kind, a cursor inside a
  character, a `format` that refuses, and a text with a NUL.

## Options

- **`wasm_frames` with more fields.** Not chosen: engines read each line as an
  offset and a name.
- **The table of functions made by the host, from `ENGINE.md`.** Not chosen: the
  host would know a language.
- **The guard as a check of how much stack is left.** No browser says it.
- **The guard with 1,200 small calls**, as in plan 013. Not chosen: see "The
  guard".
- **The history of the host moved with it.** Not chosen: the commits of
  simplecode mix it with private code.

## Steps

Each is a commit, or a few, with its checks. The user approves each push, and
the commits in simplecode, whose rules do not say that an agent makes them.

1. The host, its tests and `docs/host.md` in srepl. The toy uses it, the flake
   and the Makefile lose simplecode, and the workflow gets the job. Read the
   diff whole for anything private, also `docs/host.md`, since a push can not be
   taken back. Push, and see the job pass.
2. simplecode imports the host from srepl at that commit, and `ENGINE.md` points
   to `docs/host.md`. Its tests, its page and `make check-imports` pass as
   before.
3. `wasm_trace` and the frames, in the host, in `docs/host.md` and in `Host`.
4. `page`, `format_duration`, the example `page.rs`, and the feature of the toy.
5. The functions of a language, with the guard and the mark, the example
   `functions.rs`, and `make test-web-release`. Push.
6. simplecode takes the new commit, with `wasm_trace` in
   `tools/check_env_imports.py`, and the user publishes it. No engine imports
   the function before that.

At the end, `make test-musl`, `make coverage`, `/code-review medium` and
`/simplify` over the commits, and the plan is closed. The third wave, in sgleam,
is the first use by a language.

`AGENTS.md` changes with each step: the layout, the commands, the generated
`web/deno.lock`, the prefixes `web:` and `page:`, what the workflow runs, and in
"Exceptions" the `unsafe` of `src/page.rs` and of the functions of a language.

## What landed

All the steps, the last one with simplecode at the commit 0bfe7aa of this
repository. The user still has to publish its page, before any engine imports
`wasm_trace`. The final code passes `make check`, `make test-web` and `make
test-web-release` in Deno and Chromium, `make test-musl`, and `make coverage`
with 98% of the lines. The tests of the page passed in Firefox 153, run by hand
before the fixes of the review.

What differs from the text above, or was decided on the way:

- The example of the functions is `toy/examples/cells.rs`, since it also tests the
  frames.
- The memory of a cell counts only once the cell returns, as its names do. An
  export called `memory` that is not one does not count.
- The guard needs `opt-level = 1` for srepl in the workspace of the language too,
  as the profile here does not reach it.
- The mark is checked also when a function starts, since the end of that function
  would clear it.
- The guard takes 2.3 us for each call in Deno.
- The host keeps the error of a trap only until its frames are read, as the error
  keeps the instance that threw it.

`/code-review medium` found five defects, all fixed. Two came with the host: a
name such as `toString` was refused, and a `draw_svg` outside the memory was no
trap. What was left out is in `PENDING.md`.
