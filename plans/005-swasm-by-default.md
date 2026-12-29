# swasm as the default runtime

Status: draft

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

srepl with swasm alone has 6 crates in its tree of normal dependencies, itself
included, and with wasmtime alone 211. The source of swasm is public, so the
default no longer has to avoid it, as it did with WAMR.

## What a program loses with the default

These are differences that exist today, and become those of the default. The
README says the first three.

- **Targets.** swasm builds only for Linux on x86_64 and aarch64. On any other
  target its `build.rs` stops the build with a message that names the target. A
  program for Windows or macOS takes srepl with `default-features = false` and
  the feature `wasmtime`.
- **Speed of the code.** A cell that computes for long is slower. sgleam measured
  `fib(32)` at 187 ms on WAMR, where swasm comes from, against 126 ms on wasmtime
  (`plans/done/002-wamr-runtime.md`).
- **Stop.** A Ctrl-C ends only code that calls `env.check_interrupt`, but for
  `Swasm::stopper`. wasmtime also ends a loop that does not ask.
- **Traps.** A frame has no offset, and a trap has at most 1,024 frames.
- **Two limits of swasm**, both in `PENDING.md`: cells that tail call each other
  fill the native stack, and a function imported under a supertype of its type
  loses its own, so a cast to it in a third cell fails.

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
  and the two run on each runtime. On swasm the output with no room is
  `/dev/full`, whose writes fail. This was not run.
- `toy/tests/repl.rs` gives `--wasmtime` to the binary for wasmtime, and nothing
  for swasm. In a build with wasmtime alone `--wasmtime` also works.
- A plain `cargo test --workspace` runs swasm alone. `make test` and
  `make coverage` still run both runtimes.

At `bca9789` 141 tests pass with both runtimes, 83 with swasm alone and 87 with
wasmtime alone. After the plan the first count does not go down, and the second
goes up by the three of `toy/src/repl.rs`.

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

## The workflow

It runs `cargo test` with the default features, which would fail on Windows and
macOS. Each target of the matrix gets its flags:

| Target | Flags | Runtimes |
|---|---|---|
| the two of Linux with musl | `--features toy/wasmtime` | both |
| Windows and the two of macOS | `--no-default-features --features toy/wasmtime` | wasmtime |

The plan 003 left WAMR out of the workflow since its source was private. That
reason is gone, and the default has to be tested where the programs are released.
swasm never ran on a real aarch64, only under qemu, and never with the `musl-gcc`
of Ubuntu. A failure there that is not small goes to `PENDING.md` and to the user.

## The programs that use srepl

- **sgleam** takes srepl from the branch `main` with `default-features = false`,
  so the new default does not reach it. Its feature `wamr` asks for `srepl/wamr`,
  which `main` no longer has since `ea0ea17`. Its `Cargo.lock` holds `0bfe7aa`, so
  it builds until its next update of srepl, which has to change the feature and
  `runtime::wamr` to swasm. That is work for sgleam, and not of this plan.
- **spython** does not depend on srepl yet.

## Options weighed

- **Keep the name `native`.** It is a smaller diff, but the name says nothing
  once the other runtime is the default.
- **Both runtimes by default.** A program would pay for the 211 crates to get the
  6, and the default would still not build on Windows and macOS.
- **The default by target**: swasm on Linux, and wasmtime elsewhere. Cargo has no
  default features for a target. A dependency for a target could do it, but
  the same program would behave in another way on each system and nothing would
  say so.
- **Wait for swasm on Windows and macOS.** Nothing that uses srepl takes its
  default today, so the wait protects no one.

## Decisions for the user

1. The feature and the module are named `wasmtime`, and `native` goes away with
   no alias.
2. The default does not build on Windows and macOS until swasm does.
3. The two limits of swasm above do not hold the change.
4. The workflow tests swasm on the two targets of Linux.

## Steps

Each step is a commit, which updates the docs that it makes untrue: `AGENTS.md`,
the README, and the comments of the manifests and of the `Makefile`.

1. Rename the feature `native` to `wasmtime`, and its module, with no change of
   the default.
2. Run the tests of `toy/src/repl.rs` on each runtime.
3. Make swasm the default, with the arguments of the toy, the `Makefile` and the
   workflow, since each fails without the others.
4. `make check`, `make test`, `make coverage`, `make test-musl`, `make test-web`
   and `make test-web-release`. Then `/code-review medium` and `/simplify` over
   the commits, and the plan is closed. The workflow runs when the user pushes.
