# WAMR on the targets that sgleam and spython release

Status: done on 2026-12-29, from `5f810d3` to `0fab1a9`. Reviewed by two subagents on
2026-12-27:

- One checked the build, the tests and the CI against `build.rs`, the flake, the
  crate `cc` and the workflows of sgleam and spython. Because of it the flake
  names each compiler, the workflow does not use the flake, the tests that only
  run on Linux say so, and there is a section on the programs that use srepl.
- One checked WAMR on musl, Windows and macOS against its source, with programs
  of its own. Because of it there is a section on what the fork gives, first of
  all the stack of the main thread on musl, and one on the depth of the calls.

The author ran again the overflow on musl, and read the code of the other
findings. After the reviews the user took WAMR out of the workflow, so WAMR on
Windows and macOS left the steps.

The feature `wamr` builds only for x86_64 Linux with glibc. sgleam and spython
release five targets, the same in the `release.yaml` of both:

| Target | Runner of their CI |
|---|---|
| `x86_64-unknown-linux-musl`, static | `ubuntu-24.04` |
| `aarch64-unknown-linux-musl`, static | `ubuntu-24.04-arm` |
| `x86_64-pc-windows-msvc` | `windows-2022` |
| `x86_64-apple-darwin` | `macos-15-intel` |
| `aarch64-apple-darwin` | `macos-15` |

After this plan the feature builds for the two of Linux with musl, and for x86_64
and aarch64 Linux with glibc, where srepl is developed. Any other target is
refused, as today, with a message that names it. A workflow of GitHub tests srepl
on the five targets, with wasmtime only.

WAMR on Windows and macOS is left for later, since the user keeps WAMR out of the
workflow for now and nothing else runs it there. What the experiment and the
reviews found about them stays here, in "Later: macOS" and "Later: Windows".

## What an experiment showed

On 2026-12-27, in a copy of `cb99b87` with the source of WAMR of `flake.lock`
(`3ba562b2`), all in release for WAMR and debug for srepl, with
`--no-default-features --features toy/wamr`:

- **x86_64 musl**: all the tests pass, in a static binary. Only `build.rs`
  changed. But they run on threads that are not the main one. On the main thread
  a chain of calls between cells ends in `stack overflow` between 70 and 80
  cells. With glibc 400 pass, the most that was tried.
- **aarch64 musl**, under `qemu-aarch64`: all pass, but in one run two tests of a
  Stop failed. They are wrong, and not the port: they set the flag 50 ms after
  they start a thread, and expect the cell to run by then. If the Stop comes
  first the trap has no frames, and both tests fail the same way on x86_64 when
  the order is forced.
- **Windows**, as `x86_64-pc-windows-gnu` in Wine, with WAMR built by `zig cc`:
  92 of 94 pass. What it took is in "Later: Windows". The two that fail are
  `a_file_that_a_cell_opens_is_open_in_the_next` and
  `the_prompt_reads_inputs_and_commands` of the toy, where the output `3` of the
  first cell is missing. Both are in the WASI of WAMR for Windows, and not in
  srepl. The count flatters: `tests/ctrl_c.rs` is empty on Windows, and Wine has
  the `/proc` that the test of the memory reads.
- **macOS**: nothing ran. The headers of zig do not have `sys/timeb.h`, which
  `platform_internal.h` of WAMR includes. With an empty one, the C files that
  srepl builds pass the front end of clang for both architectures.

MinGW ignores the `__declspec(thread)` of WAMR, so all the threads shared one
limit of the native stack and most tests ended in `native stack overflow`. The
experiment changed it to `__thread`. MSVC has it, so the target of the releases
does not need the change, and it is for the fork.

## The build

`build.rs` maps `CARGO_CFG_TARGET_ARCH` and `CARGO_CFG_TARGET_OS` to
`WAMR_BUILD_TARGET` (`X86_64`, `AARCH64`) and `WAMR_BUILD_PLATFORM` (`linux`) and
gives both to cmake. The names in `wamr/CMakeLists.txt` go away.

The C compiler is the one that the crate `cc` finds for the target. Only its path
goes to cmake, in `CMAKE_C_COMPILER`, with the flags that the user has in `CC` and
`CFLAGS`. The flags that `cc` chooses are those of a debug build. When the target
is not the host, cmake also gets `CMAKE_SYSTEM_NAME` and `CMAKE_SYSTEM_PROCESSOR`.
The script runs again when a variable that it or cmake reads changes: `CC*`,
`CFLAGS*` and `CMAKE_GENERATOR`.

The shell of the flake exports `CC=gcc`, which `cc` takes for any target that has
no variable of its own, so a build for musl would use the compiler for glibc and
say nothing. So the flake sets, with full paths, `CC_<target>` and
`CARGO_TARGET_<TARGET>_LINKER` for the two musl targets, and qemu as
`CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER`.

## Later: macOS

For macOS the build passes `CMAKE_OSX_ARCHITECTURES`, and
`CMAKE_OSX_DEPLOYMENT_TARGET` with the version that
`rustc --print deployment-target` gives. Without it the C is built for the version
of the SDK, newer than that of the Rust code.

## Later: Windows

- `Options::inherit_stdio` and the descriptors that WAMR takes use `AsFd` and
  `AsRawFd`. On Windows they are `AsHandle` and `AsRawHandle`: WAMR takes a
  `HANDLE` in the same `i64`. The two forms go in a small module, so that the
  rest of `wamr.rs` has no `cfg`.
- The feature `wamr` also turns on `windows-sys`, for `ctrl_c.rs`.
- The C is C11, with `/experimental:c11atomics` only for MSVC, as in the build of
  WAMR for Windows.
- The program links `ws2_32`, `ntdll`, `bcrypt` and `pathcch`.
- With MSVC, cmake writes the library in a directory of the configuration. The
  build passes `--config Release`, and `CMAKE_ARCHIVE_OUTPUT_DIRECTORY_RELEASE`
  names the directory.
- The C uses the dynamic runtime of C, as Rust does by default. `build.rs`
  refuses `crt-static` on Windows with a message. sgleam and spython do not use
  it.
- MSVC has no labels as values, so the interpreter uses a `switch`, and is
  slower. The example `measure` has to say by how much.

## What the fork gives

This plan does not change the fork. These are for the work there. The one of musl
is needed by a step below, which then updates `flake.lock`. The others are for
later:

- **Musl, before a release**: the real size of the stack of the main thread. The
  musl of a static program answers 128 KiB, the part in use, where the limit is
  of many MiB. WAMR takes that as the whole stack, and srepl keeps 64 KiB of it.
- **Windows**: files that a cell opens, and stdin, stdout and stderr that are
  pipes, the causes of the two failures in Wine.
- **macOS**: `platform_internal.h` without `sys/timeb.h`, which nothing uses.

The limit of the stack could instead come from srepl, with
`wasm_runtime_set_native_stack_boundary`. It would be more `unsafe` code to
correct a wrong answer of WAMR, so it is not the choice.

## The depth of the calls between cells

A call from a cell to another takes about 760 bytes of the native stack with
glibc: `plans/done/002-wamr-runtime.md` has 11,000 in 8 MiB. WAMR uses at most
8 MiB of a stack. By this, and not by a run, a thread of 2 MiB has about 2,600
calls, and the 1 MiB that Windows gives to the main thread about 1,200. A program
for Windows asks for more with `/STACK:8388608`, as spython does. The doc of
`Options` says so.

## Tests

- The two tests of a Stop wait until the cell runs: it writes a byte to a pipe,
  and the thread that stops it waits for that byte. The test of `native.rs` with
  the same sleep of 50 ms changes too. This is a commit of its own, and comes
  first.
- A test runs the binary of the toy with 400 cells, each calling the one before
  it, so that the calls are on the main thread. On x86_64 musl it is a known
  failure until the fork has the fix, and fails when it starts to pass. It passes
  on aarch64 under qemu, which maps the whole stack at the start. A real machine
  should fail as x86_64 does, but none ran it.
- `make test-musl` runs the tests with `wamr` and without `native` for the two
  musl targets, the one of aarch64 under qemu. The flake gets the two C
  compilers, the two Rust targets and qemu. It is apart from `make test`, and
  runs at the end of a plan and after a change to the build or to `wamr.rs`.
  "Project" says how long it takes.
- On Windows the test of Ctrl-C is ignored with the reason, which cargo prints,
  and its item stays in `PENDING.md`. The test of the memory and `measure` read
  `/proc`. Both need the feature `wamr`, so they are for later, with macOS and
  Windows.
- The workflow runs `cargo test --workspace --target` for each of the five
  targets, with the default features, so without WAMR. This was not run before on
  musl, Windows or macOS. A defect of srepl that it finds is fixed here. One that
  is not small goes to `PENDING.md` and to the user.
- A test of `session.rs` fails if a cell takes more than 200 ms, which a loaded
  runner may do. `PENDING.md` has it.

## The programs that use srepl

sgleam and spython do not depend on srepl yet. When they do, their workflows need
the source of WAMR: a deploy key of `wamr-work`, a checkout at the commit of the
`flake.lock` of srepl, `WAMR_DIR` and cmake. The README says this. Their
repositories do not change in this plan.

## Decisions of the user

1. **The crate `cc`** is an optional build dependency of the feature `wamr`. It is
   in `Cargo.lock` already, through wasmtime. Without it `build.rs` would look for
   the compiler by hand.
2. **A workflow of GitHub, without WAMR for now.** It has the five targets on the
   runners above. It needs no secret, and nothing of the fork reaches its log.
   The flake is only for x86_64 Linux and needs the private simplecode, so the
   workflow takes Rust from rustup, at the version of the flake, and musl from the
   runner. This goes under "Exceptions" of `AGENTS.md`. `make check`,
   `make test-web` and `make test-musl` stay local.

## Options weighed

- **The crate `cmake`**, which passes the compiler and the flags to cmake. It
  adds one more crate and also chooses flags for WAMR.
- **`zig cc`** for all the targets. It is one package, but the releases use the
  compilers of each system, and it can not build for macOS as it is.
- **WAMR in the workflow**, with a read-only deploy key of `wamr-work` as a secret
  of srepl. The log is public, and a warning of the compiler quotes lines of the
  source. The user left it out for now.
- **WAMR on Windows and macOS without a test.** The code would be there and nobody
  would know that it works.

## Steps

Each step updates `AGENTS.md`, the README, `Cargo.toml` and the messages that it
makes untrue.

1. The tests of a Stop.
2. The workflow, with wasmtime, and the ignored test of Windows. The user pushes,
   or asks for the push, that runs it.
3. `build.rs` and `CMakeLists.txt` for musl and aarch64, the flake, the test of
   the 400 cells and `make test-musl`. It ends when the fork gives the stack of
   the main thread.
4. `/code-review medium` and `/simplify`. WAMR on macOS and Windows goes to
   `PENDING.md`.

## What landed

The four steps, but on swasm, which took the place of WAMR in srepl before the plan
was closed. swasm is a public project of its own that came from WAMR
(https://github.com/malbarbo/swasm), so what the text above says of the fork, of
`WAMR_DIR` and of a deploy key holds no more:

- The feature is `swasm`, a crate that Cargo takes by a git URL. Its own `build.rs`
  has the build of the C, and cmake is not used.
- It builds for x86_64 and aarch64 Linux, with glibc and musl. `make test-musl`
  passes on both, aarch64 under qemu, with the 400 cells that call each other.
- The workflow tests the five targets with wasmtime only.
- swasm on macOS and Windows is in `PENDING.md`.
