# swasm as the default runtime

Status: done on 2026-12-29, from `9c024f3` to `f2ea08f`. Reviewed on
2026-12-29 by two subagents:

- One checked the features, the rename, the tests and the `Makefile`, with a trial
  of steps 1 to 3 in a worktree, where every check it ran passed. Because of it the
  section on the tests has the layout that clippy takes and the counts of the
  trial, and the steps list the places that are easy to miss.
- One checked the targets, the workflow, the docs and the programs that use srepl,
  and ran the same cells on both runtimes. Because of it the list of what a program
  loses is longer, the crates are counted right, the section on sgleam says when
  its build breaks, and there is a fifth decision for the user.

`cargo run -p toy`, and a program that takes srepl with its default features, run
the cells on wasmtime. After this plan they run on swasm, and wasmtime is a
feature that is off, named `wasmtime`. The runtimes, the session, the shell and
the contract of a cell stay as they are.

The branch `swasm`, where swasm took the place of WAMR, is the base. `main` was
moved to its last commit, `bca9789`, with a fast-forward, before this plan was
written.

## Why

A session of a REPL is many small cells, where the time to start a cell counts
more than the speed of its code. `make measure` on 2026-12-29, at `bca9789`, on
x86_64 with a load of about 26 on the machine, so only the order of magnitude
counts:

| | wasmtime, `drc` | wasmtime, `copying` | swasm |
|---|---|---|---|
| start | 1.8 ms | 1.9 ms | 0.5 ms |
| an input | 630 us | 666 us | 46 us |
| the call in it | 5 us | 6 us | 12 us |
| memory of an input | 31 KiB | 29 KiB | 9 KiB |
| 100,000,000 cycles | 3.8 s, 3.0 GiB | 0.16 s, 45 MiB | 1.2 s, 21 MiB |

srepl with swasm alone has 5 crates in its tree of normal dependencies on x86_64
Linux, itself included, and with wasmtime alone 163. The source of swasm is
public, so the default no longer has to avoid it, as it did with WAMR.

## What a program loses with the default

These are differences that exist today, and become those of the default. The
README says the first two, and the docs of `src/runtime.rs` those of the Stop and
of the traps. The rest is written nowhere in srepl, so step 3 puts it in the doc
of `src/runtime/swasm.rs`. The numbers come from a program that ran the same cells
on both, with the default `Options`, on 2026-12-29.

- **Targets.** swasm builds only for Linux on x86_64 and aarch64. On any other
  target its `build.rs` stops the build with a message that names the target. A
  program for Windows or macOS takes srepl with `default-features = false` and
  the feature `wasmtime`.
- **Speed of the code.** A cell that computes for long is slower. sgleam measured
  `fib(32)` at 187 ms on WAMR, where swasm comes from, against 126 ms on wasmtime
  (`plans/done/002-wamr-runtime.md`).
- **Stop.** A Ctrl-C ends only code that calls `env.check_interrupt`, but for
  `Swasm::stopper`. wasmtime also ends a loop that does not ask.
- **Traps.** A frame has no offset, and a trap has at most 1,024 frames, where
  wasmtime gives all. An exception that nothing caught, and a stop of
  `Swasm::stopper`, have none.
- **Instructions.** swasm refuses, as `Why::Broken`, a cell with SIMD, with two
  memories or with a 64-bit memory. wasmtime runs the three.
- **Heap.** It has at most 1 GiB, against the 4 GiB of wasmtime. An array of
  500 MiB fits, and one of 900 MiB is a `FullHeap`.
- **Calls between cells.** They take the stack of the thread, and not that of
  `Options`. A recursion between two cells passed 12,000 calls and failed before
  16,000 on the main thread, and passed 2,600 and failed before 4,000 on a thread
  of 2 MiB. wasmtime passed 16,000 on the main thread.
- **WASI.** The stdin, stdout and stderr are a `File` each, so a program can not
  give a buffer in memory. The path of a directory has to be UTF-8, with no `::`.
- **Threads.** `Swasm` is not `Send`, and `Wasmtime` is, so the runtime stays on
  the thread that made it.
- **Notice.** A binary with swasm has to carry the notice of the BSD licence that
  `ATTRIBUTIONS.md` of swasm gives. The README of srepl has to say so.
- **Two limits of swasm**, both in `PENDING.md`: cells that tail call each other
  fill the native stack, and a function imported under a supertype of its type
  loses its own, so a cast to it in a third cell fails.

Not all is a loss. The default stack is 64 MiB and not 512 KiB, so a recursion
inside a cell passes 100,000 calls, where wasmtime ends at about 16,000. The heap
frees cycles, which `drc`, the default of wasmtime, keeps. Only swasm takes
functions of the language, in `Swasm::with_host`. Both runtimes need a C compiler.

On another target, the build with the default ends in the panic of `build.rs`:
`swasm runs on Linux on x86_64 and aarch64, and not on wasi on wasm32`, seen with
`--target wasm32-wasip1`. The message is of swasm and does not know the feature
`wasmtime`, so the README gives the way out, also for the toy:
`cargo run -p toy --no-default-features --features wasmtime`.

## The features

In `Cargo.toml` of srepl:

```toml
default = ["swasm"]
swasm = ["dep:libc", "dep:swasm"]
wasmtime = ["dep:libc", "dep:wasmtime", "dep:wasmtime-wasi", "dep:windows-sys"]
```

- `native` becomes `wasmtime`, and `src/runtime/native.rs` becomes
  `src/runtime/wasmtime.rs`, so `runtime::native::Wasmtime` is
  `runtime::wasmtime::Wasmtime`. swasm is native too, so the old name no longer
  tells one from the other. No alias stays: neither sgleam nor spython names
  `srepl/native` or `runtime::native`.
- The module does not hide the crate of the same name. `use wasmtime::...` in
  `src/runtime/wasmtime.rs`, and `wasmtime::Engine` in `src/runtime/ctrl_c.rs`,
  mean the crate and compile as they are. Only `src/runtime.rs`, which declares the
  module, would need `::wasmtime`, and it does not name the crate.
- The features add up: with both on, both modules are there, and the program
  chooses, as today.
- With neither, srepl has only the shell and the session, as sgleam uses it and
  as an engine that is a wasm module does.

The toy has the same two features and the same default. With no argument it runs
on swasm if the build has it, and else on wasmtime. `--wasmtime` asks for
wasmtime in a build that has it. `--swasm` goes away.

## The tests

- Two tests of `toy/src/repl.rs` run on wasmtime only, and a third, that of the
  full session, needs no runtime but is behind the same `cfg`. With the new
  default a plain `cargo test` would leave them out. The third loses the `cfg`,
  and the two run on each runtime, with the `Engine` and the `on_each_runtime!` of
  `tests/common/mod.rs`. On swasm the output with no room is `/dev/full`, whose
  writes fail. A trial passed on both, and with `/dev/null` in its place the test
  failed, as it should.
- The module of these tests is under a plain `#[cfg(test)]`, and the two that need
  a runtime are in a module inside it, with the `cfg` of the features. Under
  `#[cfg(all(test, ...))]` clippy refuses the `unwrap` of a function that has no
  `#[test]`, as a case of `on_each_runtime!` is.
- `toy/tests/repl.rs` gives `--wasmtime` to the binary for wasmtime, and nothing
  for swasm. In a build with wasmtime alone `--wasmtime` also works.
- A plain `cargo test --workspace` runs swasm alone. `make test` and
  `make coverage` still run both runtimes.

At `bca9789` 141 tests pass with both runtimes, 83 with swasm alone and 87 with
wasmtime alone. In the trial of steps 1 to 3 they were 143, 86 and 87: the two
tests that now run on swasm too, and, with swasm alone, also that of the full
session.

## The commands

- `CARGO_FLAGS` is `--workspace --features toy/wasmtime`, which has both.
- `make check` runs clippy with both, with swasm alone (`--workspace`), with
  wasmtime alone (`--workspace --no-default-features --features toy/wasmtime`),
  and for the browser. The one with wasmtime alone is new: it is what Windows and
  macOS build, and nothing else here would lint it.
- `make test-musl` runs `cargo test --workspace` for its two targets.
- `make measure` builds with `--features wasmtime`.
- `make test-web` and `make test-web-release` do not change, as they turn the
  default off.
- `scripts/coverage.sh` does not change, as it takes the features from
  `CARGO_FLAGS`.

## The workflow

It runs `cargo test` with the default features, which would fail on Windows and
macOS. Each target of the matrix gets its flags:

| Target | Flags | Runtimes |
|---|---|---|
| the two of Linux with musl | `--features toy/wasmtime` | both |
| Windows and the two of macOS | `--no-default-features --features toy/wasmtime` | wasmtime |

The plan 003 left WAMR out of the workflow since its source was private. That
reason is gone, and the default has to be tested where the programs are released.
It needs no secret: `git ls-remote` of swasm answers with no credentials, and
`Cargo.lock` has its commit, so `--locked` holds.

On 2026-12-29 all the tests passed with both runtimes for
`x86_64-unknown-linux-musl`, with the `musl-gcc` of Debian 13 (gcc 14.2) as the
compiler and the linker, as the workflow does. That of Ubuntu 24.04 was not run.
The C includes no header of the kernel, which `musl-gcc` does not find, so it
should build there too. swasm never ran on a real aarch64, only under qemu, and
never with `musl-gcc` there. Its atomics call `__aarch64_*` functions, which the
`compiler_builtins` of Rust has, so the link should pass. A failure there that is
not small goes to `PENDING.md` and to the user.

## The programs that use srepl

- **sgleam** takes srepl from the branch `main` with `default-features = false`,
  so the new default does not reach it. Its feature `wamr` asks for `srepl/wamr`,
  which `main` no longer has since `ea0ea17`. Its `Cargo.lock` holds `0bfe7aa`, so
  it builds until its next update of srepl. Cargo then refuses to resolve, also
  with the feature `wamr` off, since the manifest names a feature that is not
  there. That update has to change the feature and `runtime::wamr` to swasm. The
  `main` on GitHub has `ea0ea17` already, so this does not wait for this plan, and
  this plan does not make it worse. That is work for sgleam, and not of this plan.
- **spython** does not depend on srepl yet.

## Options weighed

- **Keep the name `native`.** It is a smaller diff, but the name says nothing
  once the other runtime is the default.
- **Both runtimes by default.** A program would pay for the 163 crates to get the
  5, and the default would still not build on Windows and macOS.
- **The default by target**: swasm on Linux, and wasmtime elsewhere. Cargo has no
  default features for a target. A dependency for a target could do it, but
  the same program would behave in another way on each system and nothing would
  say so.
- **Wait for swasm on Windows and macOS.** Nothing that uses srepl takes its
  default today, so the wait protects no one.

## Decisions for the user

1. The feature and the module are named `wasmtime`, and `native` goes away with
   no alias. **Accepted on 2026-12-29.**
2. The default does not build on Windows and macOS until swasm does. **Accepted on
   2026-12-29, for now**: to make swasm work on both is the next work after this
   plan, and has a plan of its own.
3. The two limits of swasm above do not hold the change. **Accepted on
   2026-12-29.**
4. The workflow tests swasm on the two targets of Linux. **Accepted on 2026-12-29.**
5. Whether the other losses hold the change: no SIMD, a single memory of 32 bits,
   a heap of 1 GiB, calls between cells on the stack of the thread, and a runtime
   that is not `Send`. No program that uses srepl meets them through the default
   today. **On 2026-12-29 the user put them off**: they are in `PENDING.md`, to find
   later which are real limits and which can be fixed, and do not hold the change.

## Steps

Each step is a commit, which updates the docs that it makes untrue: `AGENTS.md`,
the README, and the comments of the manifests and of the `Makefile`. These are
easy to miss:

- `src/runtime.rs`, whose first doc names `native`, and where `cargo fmt` puts the
  module `wasmtime` after `swasm`;
- the module `native` in `tests/common/mod.rs`;
- in `toy/Cargo.toml`, the `required-features` of the example `measure`, and the
  comment of the feature `swasm`, which names `--swasm`;
- the comment over the jobs of `ci.yaml`, and `AGENTS.md` where it says that the
  workflow has wasmtime only;
- the comment of the feature `native` in `Cargo.toml`, since an engine that is a
  wasm module now turns swasm off, which does not build there;
- the commands in the docs of `toy/src/main.rs` and `toy/examples/measure.rs`;
- the README, where swasm is behind a feature and `cargo run -p toy` runs
  anywhere;
- the item of `PENDING.md` on Windows and macOS, where the default now fails.

1. Rename the feature `native` to `wasmtime`, and its module, with no change of
   the default.
2. Run the tests of `toy/src/repl.rs` on each runtime.
3. Make swasm the default, with the arguments of the toy, the `Makefile` and the
   workflow, since each fails without the others.
4. `make check`, `make test`, `make coverage`, `make test-musl`, `make test-web`,
   `make test-web-release` and `make measure`. Then `/code-review medium` and
   `/simplify` over the commits, and the plan is closed. The workflow runs when
   the user pushes.

## What landed

The four steps, as they are above, but for two details. The workflow gives
`--features toy/wasmtime` to every target, and Windows and macOS add
`--no-default-features`. The tests of `toy/src/repl.rs` that need a runtime are in
a module beside `tests`, and not inside it.

143 tests pass with both runtimes, 86 with swasm alone and 87 with wasmtime alone,
and the coverage is 98.67% of the lines. `make check`, `make test-musl`,
`make test-web`, `make test-web-release` and `make measure` pass, with no browser,
as `CHROMIUM` was not set. `/code-review medium` found nothing important.

The workflow passed on its six jobs at `845d231`, on 2026-12-29: 143 tests with both
runtimes on each Linux, so swasm ran on a real aarch64 and with the `musl-gcc` of
Ubuntu, and wasmtime alone on Windows and macOS. The limits of swasm to verify, and
its port to Windows and macOS, which is the next work, are in `PENDING.md`.
