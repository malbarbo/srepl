# WAMR on the targets that sgleam and spython release

Status: draft

The feature `wamr` builds only for x86_64 Linux with glibc. sgleam and spython
release five targets, the same in the `release.yaml` of both:

| Target | Runner of their CI |
|---|---|
| `x86_64-unknown-linux-musl`, static | `ubuntu-24.04` |
| `aarch64-unknown-linux-musl`, static | `ubuntu-24.04-arm` |
| `x86_64-pc-windows-msvc` | `windows-2022` |
| `x86_64-apple-darwin` | `macos-15-intel` |
| `aarch64-apple-darwin` | `macos-15` |

After this plan the feature builds for the five, and for x86_64 and aarch64 Linux
with glibc, where srepl is developed. Any other target is refused, as today, with
a message that names it.

## What an experiment showed

On 2026-12-27, in a copy of `cb99b87` with the source of WAMR of `flake.lock`
(`3ba562b2`), all in release for WAMR and debug for srepl, with
`--no-default-features --features toy/wamr`:

- **x86_64 musl**: all the tests pass, in a static binary. Only `build.rs`
  changed.
- **aarch64 musl**, under `qemu-aarch64`: all pass, but in one run two tests of a
  Stop failed. They are wrong, and not the port: they set the flag 50 ms after
  they start a thread, and expect the cell to run by then. If the Stop comes
  first the trap has no frames, and both tests fail the same way on x86_64 when
  the order is forced.
- **Windows**, as `x86_64-pc-windows-gnu` in Wine, with WAMR built by `zig cc`:
  93 of 95 pass. What it took is in "Windows". The two that fail are
  `a_file_that_a_cell_opens_is_open_in_the_next`, whose cell ends in its
  `unreachable`, so a call of WASI answered other than on Linux, and
  `the_prompt_reads_inputs_and_commands` of the toy, where the output `3` of the
  first cell is missing.
- **macOS**: nothing ran. The headers of zig do not have `sys/timeb.h`, which
  `platform_internal.h` of WAMR includes. The SDK of Apple may.

MinGW ignores the `__declspec(thread)` of WAMR, so all the threads shared one
limit of the native stack and most tests ended in `native stack overflow`. The
experiment changed it to `__thread`. MSVC has it, so the target of the releases
does not need the change, and it is for the fork.

## The build

`build.rs` maps `CARGO_CFG_TARGET_ARCH` and `CARGO_CFG_TARGET_OS` to
`WAMR_BUILD_TARGET` (`X86_64`, `AARCH64`) and `WAMR_BUILD_PLATFORM` (`linux`,
`darwin`, `windows`) and gives both to cmake. The names in
`wamr/CMakeLists.txt` go away.

The C compiler is the one that the crate `cc` finds for the target. It follows
`CC_<target>` and `TARGET_CC`, and finds `musl-gcc` and
`aarch64-linux-musl-gcc` by itself, as for the C of wasmtime. For Windows cmake
finds MSVC by itself. When the target is not the host, cmake also gets
`CMAKE_SYSTEM_NAME` and `CMAKE_SYSTEM_PROCESSOR`.

With MSVC, cmake writes the library in a directory of the configuration, so the
build passes `--config Release` and `build.rs` sets the directory of the output.

## Windows

- `Options::inherit_stdio` and the descriptors that WAMR takes use `AsFd` and
  `AsRawFd`. On Windows they are `AsHandle` and `AsRawHandle`: WAMR takes a
  `HANDLE` in the same `i64`. The two forms go in a small module, so that the
  rest of `wamr.rs` has no `cfg`.
- The feature `wamr` also turns on `windows-sys`, for `ctrl_c.rs`.
- The C is C11, with `/experimental:c11atomics`, as in the build of WAMR for
  Windows.
- The program links `ws2_32`, `ntdll`, `bcrypt` and `pathcch`.
- MSVC has no labels as values, so the interpreter uses a `switch`, and is
  slower. `make measure` says by how much.
- The two tests that failed in Wine are looked at on a real Windows. A defect of
  WAMR goes to the fork.

## Tests

- The two tests of a Stop wait until the cell runs: it writes a byte, and the
  thread that stops it waits for that byte. This is a commit of its own, and
  comes first.
- `make test-musl` runs the tests with `wamr` and without `native` for the two
  musl targets, the one of aarch64 under qemu. The flake gets the two C
  compilers, the two Rust targets and qemu. It is apart from `make test`, and
  runs at the end of a plan and after a change to the build or to `wamr.rs`.
- The other three targets need a CI, which srepl does not have.

## Decisions of the user

1. **The crate `cc`**, as a build dependency of the feature `wamr`. It is in
   `Cargo.lock` already, through wasmtime. Without it `build.rs` would look for
   the compiler by hand.
2. **How to test Windows and macOS.** A workflow of GitHub in srepl, with the
   five targets on the runners above. The fork is private, so the workflow needs
   a read-only deploy key of `wamr-work` as a secret of srepl, which is public.
   The secret is not given to a pull request from a fork. The log of the build is
   public, and a warning of the compiler quotes lines of the source.
   The other way is to test on machines of the user.

## Options weighed

- **The crate `cmake`**, which passes the compiler and the flags to cmake. It
  adds one more crate and also chooses flags for WAMR.
- **`zig cc`** for all the targets. It is one package, but the releases use the
  compilers of each system, and it can not build for macOS as it is.
- **Windows and macOS later**, with only musl now. It is the smaller plan, and
  what the experiment proved. The steps below come in this order, so it is also
  where the work can stop.

## Steps

1. The two tests of a Stop.
2. `build.rs` and `CMakeLists.txt` for musl and aarch64, the flake, and
   `make test-musl`.
3. The workflow, with the two Linux targets.
4. macOS.
5. Windows.
6. `AGENTS.md`, the README, `Cargo.toml` and the messages, each in the commit
   that makes them untrue. Then `/code-review medium` and `/simplify`.
