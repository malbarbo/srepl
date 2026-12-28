# AGENTS.md

## This file

This file holds what an agent needs to work on the project today: no
history, no counts that a run changes, no log of a session. Those live in a
plan, in `PENDING.md`, or in git. Reference material, such as a schema or a
protocol, lives in `docs/`, and "Project" points to it. Keep "Project" under
about 150 lines.

## Dependencies

A dependency has a comment next to its entry that says why the project
needs it. Turn off the default features you do not use.

## Types

Make invalid states unrepresentable. If a value the type allows makes no
sense, change the type.

- An enum with data, not flags or `Option` fields of which only some
  combinations make sense.
- A newtype for a value with a rule of its own, such as an id, a non-empty
  list, or a checked path. Its constructor checks the rule once, and the rest
  of the code trusts the type.
- Parse, don't validate. Turn raw input into a typed value at the edge, and
  pass the typed value inward.
- No strings for what has a fixed set of values.

`unsafe` is used only in the areas listed under "Exceptions", such as an
FFI module, each with its reason.

## Functions

Prefer pure functions: a function takes what it needs as arguments and
returns the result. I/O, the clock, the environment, and global state stay
at the edges of the program, out of the logic in the middle. A pure
function is tested without setup.

Before you write logic the code already has, call the function that has it,
and move it to a shared place if you need to.

## Errors

A failure says what failed and stops. No error is swallowed, and no fallback
hides it. Input the program does not support is refused with a message,
never ignored. Code that is not done yet fails with a message that names
what is missing, such as `todo!("...")`. Do not write code for a case
nothing uses yet: no speculative parameter, field, or shim.

## Comments

A comment says why, not what the code already says. Never tell history in a
comment.

## Build and test

The project has a `flake.nix` that makes the build reproducible: it gives
the toolchain and every tool and system library that the build and the
checks need, and `flake.lock` is committed. The build and the checks do not
depend on anything installed on the machine outside the flake. A new tool
goes into the flake in the same commit that starts to use it, and an update
of `flake.lock` is a commit of its own.

Before you call a change done, run the checks of its language. If the
project has a target that wraps them, such as `make check`, use it. Extra
commands, such as for wasm or Windows, are listed under "Project".

Rust:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

New code that runs in a browser or under Deno is TypeScript, not
JavaScript. A file that a tool requires in JavaScript, such as a Gleam FFI
`.mjs`, stays JavaScript and is listed under "Exceptions".

```sh
deno fmt
deno lint
deno check
```

Python code has type annotations, and `ty` checks them:

```sh
ruff format
ruff check
ty check
```

Nix, for `flake.nix` and any other `.nix` file:

```sh
nixfmt flake.nix
```

A warning is an error, and so is code that a formatter would change, even
when it was there before your change. Fix such old problems in a commit of
their own, before the change. If the fix is large or changes behavior, add
it to `PENDING.md` and tell the user instead; then you may commit with only
those old warnings failing, and the commit message says so.

The project's lints live in `[lints]` of `Cargo.toml`. To silence a lint for
some code, put the `#[allow]` or `#[expect]` on the item, with a comment
that says why; the same holds for `# type: ignore`, `noqa` and
`deno-lint-ignore`. Never on a whole module or crate. An old `#![allow]` on
a module or crate goes to `PENDING.md`; it is not removed as part of another
change.

A unit test lives in a `#[cfg(test)]` module in the file it tests, and may
use private items. An integration test lives in `tests/` and uses only the
public API of the crate or its binary.

The default test command, the one you run after each change, finishes in
under a minute. Slow tests, such as integration tests, a corpus or image
snapshots, stay out of it, behind `--ignored`, a feature or a target of
their own. "Project" says how to run them, how long they take, and when,
such as at the end of a plan. If the default command takes more than a
minute, say so, and add an item to `PENDING.md` to move the slow tests out.

The default test command, without the slow tests, reaches the minimum line
coverage set under "Project". Coverage is measured by a command of its own,
also listed there, which runs the same tests and fails below the minimum.
Run it at the end of a plan or a wave, and, outside a plan, after a change
that adds code. When it fails, write the missing tests; never lower the
minimum or exclude code to make it pass.

A project that existed before this rule may start with a lower minimum: the
coverage it has when it adopts the rule. That minimum is listed under
"Exceptions", with an item in `PENDING.md` to reach the standard one. It
only goes up.

New behavior gets its tests in the same commit. A bug fix starts with a
failing test, when one can be written. Write the test first and see it fail,
then write the fix; the test and the fix go in the same commit.

A new test or assertion must be seen failing before you trust it: run it
against the code without the fix, or break the code on purpose. After you
add tests, check that the count of tests that ran went up.

Never make a failing test pass by weakening its assertion, deleting it, or
ignoring it. Fix the code, or list the test as a known failure with the
reason. A listed test that starts to pass fails the run.

A test that needs a missing tool or file fails, or prints that it skipped.
It never passes in silence.

A test that fails only some of the time is a bug. Never hide it with a
sleep, a retry, or a longer timeout. Run it alone once to tell a flaky test
from a broken one, and put a flaky one in `PENDING.md` with the output of
the failure.

When a test fails, find the cause and look for its other effects before you
patch the one case that failed.

When a reference program exists, such as the original of a port, CPython or
the JVM, the expected result of a test comes from running it, not from
writing it by hand.

A change made for speed is measured before and after, with the same build
and flags, and the numbers go in the commit message.

## Generated and vendored files

Never edit a generated file or a snapshot by hand. Change its source,
regenerate it with the project's command in the same commit, and read the
diff of what was regenerated. Do not edit a vendored copy of another project
either: updating it is a commit of its own, and formatters and lints stay
off it. "Project" lists the generated and vendored paths and the command
that regenerates each.

## Plans

Something new, such as a feature, starts with a plan in `plans/NNN-slug.md`,
numbered in the order the plans are written. A plan is one file, and the
options it weighed are its "Options" section. There is no `changelog/`: the
reason for a decision lives in the plan or in the commit message. The
first paragraph after the title is the status line:

- `Status: draft`
- `Status: reviewed`, with each reviewer (the user, or a subagent), what each
  one checked, and what changed because of it
- `Status: in progress, from <commit>`, the commit the work starts from
- `Status: done`, with the date and the last commit of the work
- `Status: dropped`, with the reason

When the work is done, close the plan. It gets a last section, "What
landed", and what was left out goes to `PENDING.md`. The same commit sets
the status to done and moves the plan to `plans/done/` with `git mv`.

## Commits

An agent commits on its own once a change is done and its checks pass,
inside a plan or outside one. One change per commit. Write the subject
before you start; if it does not fit in one concrete line, split the
change. A refactor and the fix it prepares are two commits. A change that
makes `AGENTS.md`, the README, or a doc untrue updates it in the same
commit.

The subject says what the change does to the code:

- A prefix for the part of the tree, then a lowercase sentence:
  `cli: say that a directory is not a module`. The prefixes are listed
  under "Project"; a small project with no parts may drop the prefix.
- Imperative mood, active voice.
- Name the concrete thing that changed and what happened to it, such as a
  function, a command, a flag or a message, so the reader knows what to
  look for in the diff.
- No rhetorical contrast, no metaphor, no joke.
- Under about 65 characters, no period at the end.

The body is optional. Write one when the subject leaves something out,
which is usually why. Say what was wrong, then what the change does, in two
to four sentences, one paragraph, wrapped at 72 columns. No bullet lists, no
list of files, no narration of the process (`also`, `while at it`,
`cleaned up`).

No trailers in a commit message or in the description of a pull request:
no `Co-Authored-By`, no `Signed-off-by`, no `Generated with`, no session
link. This rule overrides the default attribution of any tool.

Never commit a credential, a personal address, the name of a machine, or an
absolute path from your machine. Never rewrite a commit that was pushed.

## Pending and bugs

`PENDING.md` is the index of what is open: a bug, a problem found on the
way, something a session could not finish, and something the user put off.
One line per item, with where its detail lives: a plan, `bugs/`, or the line
itself. The line goes in the commit that puts the work off, or in a commit
of its own, and the commit that closes the item deletes the line.

A bug found in another project, such as an upstream or a dependency, gets a
directory of its own in `bugs/`, listed in `bugs/README.md`. The directory
holds a `README.md` with the kind, the component, the version, whether it
was reported, and how to reproduce it, and the files the reproduction needs.
If the bug affects this project, it also gets a line in `PENDING.md`.

## Language

Everything in the repository is in English, whatever the language of the
conversation: names in the code, comments, messages of the program, commit
messages, docs, and the files of the agent (`AGENTS.md`, `PENDING.md`,
`plans/`, `bugs/`). Documentation for the users of the program may be in
their language, as "Project" says.

## Project

srepl is a library for REPLs that compile each input to a WasmGC module. It
links the module to those of the earlier inputs, runs it, and answers the
`:` commands of the prompt. It does not know the language: a compiler gives
it modules and names.

### Layout

- `src/runtime.rs`: the trait of the engine that runs the cells.
  `src/runtime/native.rs` is the one on wasmtime, behind the feature
  `native`. `src/runtime/wamr.rs` is the one on the interpreter of WAMR, behind
  the feature `wamr`. `src/runtime/host.rs` is the one of an engine that is a
  wasm module, on the host in `web/`.
- `web/`: the host that runs the modules of an engine in a browser, in
  TypeScript, with its tests in `web/tests/`. `docs/host.md` is its contract. A
  page imports it from a commit of this repository, and nothing in it names a
  page or a language. `web/deno.json` is the configuration of all the TypeScript
  here, also of `toy/web/`.
- `wamr/`, which `build.rs` calls: builds WAMR, from the source in `WAMR_DIR`. The flake
  gives it, from a fork in a private repository. To change both at once, set
  `WAMR_DIR` to a local copy before `nix develop`.
- `src/session.rs`: links and runs the cells. Its doc is the contract of a
  cell.
- `src/shell.rs`: the `:` commands, over a trait that a language implements.
- `src/page.rs`: the exports that a page calls in an engine that is a wasm
  module, over a trait that a language implements.
- `tests/runtimes/`: what every runtime does, from one list that runs on each.
  What is of one runtime is tested in its module.
- `toy/`: a small sequential language that tests srepl, with its REPL. The main
  test, `toy/tests/sequential.rs`, compares an input with the same phrases cut
  into many, and with an evaluator that uses no wasm. `toy/src/syntax.rs` has
  the grammar. `toy/web/` runs the toy in Deno, on the host in `web/`.
  `toy/examples/page.rs` is the toy as an engine that a page loads, and
  `toy/examples/cells.rs` an engine whose inputs are the cells. The examples
  of the type `cdylib` need the feature `page` of the toy, which only a build for
  wasm turns on.

Generated: `web/deno.lock`, which Deno writes when `deno check --config
web/deno.json web` runs after a change to the imports of `web/deno.json`.

### Commands

`nix develop` gives the tools. In it:

- `make check` runs the formatters and the lints, also of the builds for WAMR
  alone and for the browser.
- `make test` runs the default tests.
- `make test-musl` runs the tests with WAMR alone in the static programs of
  x86_64 and aarch64 Linux, the second under qemu. It takes a minute and a half
  with its build. Run it after a change to `wamr/`, `src/runtime/wamr.rs` or the
  flake, and at the end of a plan.
- `make test-web` runs the tests of the host, and the toy on it, in Deno, and
  some of them also in a page, if `CHROMIUM` names a browser. It takes a few
  seconds after a build of its own. Run it after a change to the host, the
  runtime, the session or the toy, and at the end of a plan.
- `make test-web-release` runs the tests of the functions of a language on a
  release build after `wasm-opt -Oz`, in Deno and in the page. Run it after a
  change to `src/runtime/host/functions.rs`, and at the end of a plan.
- `make measure` shows the time and the memory of a session on wasmtime, on
  WAMR, in Deno and, if `CHROMIUM` names a browser, in a page. The time changes
  a lot with the load of the machine.
- `make coverage` runs them again and fails under the minimum line coverage,
  which is 80%.

`.github/workflows/ci.yaml` runs `cargo test` on Linux with musl, Windows and
macOS, at each push. It has wasmtime only, since the source of WAMR is private.
On Linux it also runs `make test-web`, with the version of Deno of the flake,
which the workflow names.

### Conventions in the code

- No type, name or message of srepl mentions a language that uses it. What
  one language needs goes in that language, or in srepl in a form that any
  language can use.

### Exceptions

The workflow of GitHub does not use the flake, which is only for x86_64 Linux and
needs a private repository. It takes the version of Rust from `flake.nix`, and
the C compiler from the machine that runs it.

`unsafe` is used in four places:

- `src/runtime/ctrl_c.rs`, since the handler of a signal is installed with a C
  call;
- `src/runtime/host.rs` and `src/runtime/host/functions.rs`, since the imports of
  the host take pointers, and the functions of a language are exports, whose
  guard needs volatile reads and writes;
- `src/page.rs`, since the exports that a page calls take pointers;
- `src/runtime/wamr.rs`, since the functions of WAMR are C functions.

### Commits

Prefixes: `runtime:`, `session:`, `shell:`, `page:`, `web:`, `toy:`, `tests:`,
`docs:`, `plans:`, and `all:` when a change crosses them.
